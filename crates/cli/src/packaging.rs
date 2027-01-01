use crate::build_target::BuildTarget;
use anyhow::{Context, Result, bail, ensure};
use bbtree::unsync::BBTreeMap;
use std::{fs, path::Path};

pub fn package_app(
  out: &Path,
  files: &BBTreeMap<String, String>,
  runtime: &Path,
  root: &Path,
  target: BuildTarget,
  app_binary: Option<&Path>,
) -> Result<usize> {
  let omapp_runtime::bundle::Package {
    name,
    product_name,
    version,
    identifier,
    features,
    webview,
  } = omapp_runtime::bundle::Package::parse(files.get("package.json").map(String::as_str))?;
  let enabled = |feature| features.has(feature);
  let webgpu = omapp_runtime::gpu::library_name(target.platform)
    .filter(|_| enabled(omapp_runtime::bundle::Feature::WebGpu));
  // FFmpeg is LGPL, so it ships as its own library with its license, which users can replace.
  let media = if enabled(omapp_runtime::bundle::Feature::Media) {
    let ffmpeg = omapp_runtime::player::ffmpeg_name(target.platform);
    ensure!(
      runtime.canonicalize()?.with_file_name(ffmpeg).is_file(),
      "The media feature needs FFmpeg next to the runtime. Run bash scripts/build-ffmpeg.sh, then cargo build --workspace --release."
    );
    vec![ffmpeg, "FFmpeg.LICENSE"]
  } else {
    Vec::new()
  };
  // libghostty-vt is in the terminal library, so its license ships with it.
  let terminal = enabled(omapp_runtime::bundle::Feature::Terminal).then(|| {
    [
      omapp_runtime::terminal::library_name(target.platform),
      omapp_runtime::terminal::LICENSE,
    ]
  });
  if target.platform == "windows" {
    for value in [&name, &product_name] {
      let stem = value.split('.').next().unwrap().to_ascii_uppercase();
      ensure!(
        !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
          && !matches!(
            stem
              .strip_prefix("COM")
              .or_else(|| stem.strip_prefix("LPT")),
            Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
          ),
        "Invalid Windows filename: {value}"
      );
    }
  }
  let executable_name = if target.platform == "windows" {
    format!("{name}.exe")
  } else {
    name.clone()
  };
  ensure!(
    !files.contains_key(&executable_name)
      && !matches!(
        executable_name.to_ascii_lowercase().as_str(),
        "app.bundle" | ".omapp-build" | "node_modules"
      ),
    "Executable name conflicts with a bundle file: {executable_name}"
  );
  fs::create_dir_all(out.parent().context("Missing output parent")?)?;
  let root = root.canonicalize()?;
  let output = out
    .parent()
    .unwrap()
    .canonicalize()?
    .join(out.file_name().context("Missing output name")?);
  // The files and folders of package.json `files`, with the rules of npm: the items match in order and the
  // last match wins, `!` excludes, a folder takes all its contents, and a file named literally always ships.
  let manifest = root
    .ancestors()
    .map(|directory| directory.join("package.json"))
    .find(|path| path.is_file());
  let base = manifest
    .as_deref()
    .and_then(Path::parent)
    .unwrap_or(&root)
    .to_owned();
  let package: serde_json::Value = match &manifest {
    Some(manifest) => serde_json::from_str(crate::unmarked(&fs::read_to_string(manifest)?))
      .with_context(|| format!("Invalid package metadata in {}", manifest.display()))?,
    None => serde_json::Value::Null,
  };
  let mut copies = Vec::new();
  {
    let mut rules = Vec::new();
    let mut strict = Vec::new();
    for item in package
      .get("files")
      .map(|files| {
        files
          .as_array()
          .context("package.json files must be an array")
      })
      .transpose()?
      .into_iter()
      .flatten()
    {
      let item = item
        .as_str()
        .context("package.json files must be strings")?;
      let (include, pattern) = item
        .strip_prefix('!')
        .map_or((true, item), |pattern| (false, pattern));
      let pattern = pattern
        .trim_start_matches("./")
        .trim_start_matches('/')
        .trim_end_matches('/');
      let pattern = if pattern.ends_with("/*") {
        format!("{pattern}*")
      } else {
        pattern.to_owned()
      };
      let kind = (!pattern.contains(['*', '?', '[']))
        .then(|| fs::metadata(base.join(&pattern)).ok())
        .flatten();
      if let Some(kind) = &kind {
        base
          .join(&pattern)
          .canonicalize()?
          .strip_prefix(&root)
          .ok()
          .filter(|relative| !relative.as_os_str().is_empty())
          .with_context(|| format!("{item} of package.json files must be inside the app folder"))?;
        if kind.is_dir() {
          rules.push((format!("{pattern}/**"), include));
        } else if include {
          strict.push(pattern.clone());
        }
      }
      rules.push((pattern, include));
    }
    let prefix = root
      .strip_prefix(base.canonicalize()?)
      .unwrap_or(Path::new(""))
      .to_string_lossy()
      .replace('\\', "/");
    let matches = |pattern: &str, path: &str| {
      let name = if pattern.contains('/') {
        path
      } else {
        path.rsplit('/').next().unwrap()
      };
      crate::bundler::glob(pattern.as_bytes(), name.as_bytes())
    };
    let mut directories = if rules.is_empty() && strict.is_empty() {
      Vec::new()
    } else {
      vec![(root.clone(), prefix)]
    };
    while let Some((directory, path)) = directories.pop() {
      for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        let source = entry.path();
        let name = entry.file_name();
        if source == output || matches!(name.to_str(), Some(".git" | "node_modules")) {
          continue;
        }
        let name = name.to_string_lossy();
        let path = if path.is_empty() {
          name.into_owned()
        } else {
          format!("{path}/{name}")
        };
        let included = rules
          .iter()
          .rev()
          .find(|(pattern, _)| matches(pattern, &path))
          .is_some_and(|(_, include)| *include);
        let relative = source.strip_prefix(&root)?.to_owned();
        if entry.file_type()?.is_dir() {
          // A folder that no rule takes is still searched when a rule with a path can match inside it.
          if included
            || rules.iter().any(|(pattern, include)| {
              let mut parts = pattern.split('/');
              *include
                && pattern.contains('/')
                && path.split('/').try_for_each(|segment| match parts.next() {
                  Some("**") => Err(true),
                  Some(part) if crate::bundler::glob(part.as_bytes(), segment.as_bytes()) => Ok(()),
                  _ => Err(false),
                }) != Err(false)
            })
          {
            if included {
              copies.push((source.clone(), relative, false));
            }
            directories.push((source, path));
          }
        } else if included || strict.contains(&path) {
          copies.push((source, relative, false));
        }
      }
    }
  }
  // Resources can include a separate dependency tree for a helper process. An item is a path, which keeps its place,
  // or `{ from, to, filter }` of electron-builder. `extraFiles` go beside the resources: into `Contents` on macOS.
  let base = base.canonicalize()?;
  let (platform_key, node_platform) = match target.platform {
    "macos" => ("mac", "darwin"),
    "windows" => ("win", "win32"),
    platform => (platform, platform),
  };
  for (key, beside) in [("extraResources", false), ("extraFiles", true)] {
    for resources in [&package[key], &package[platform_key][key]] {
      if resources.is_null() {
        continue;
      }
      for item in resources
        .as_array()
        .with_context(|| format!("{key} must be an array"))?
      {
        let expand = |text: &str| {
          text
            .replace("${arch}", target.arch)
            .replace("${platform}", node_platform)
        };
        let from = item.as_str().or(item["from"].as_str()).map(expand);
        let from = from.with_context(|| format!("{key} must be paths or objects with `from`"))?;
        let path = base.join(&from);
        let source = path
          .canonicalize()
          .with_context(|| format!("Missing resource {from}"))?;
        // A `from` can go through a link of a package manager, as `node_modules/pkg` of pnpm.
        let inside = match item.is_object() {
          true => Path::new(&from).components().all(|part| {
            matches!(
              part,
              std::path::Component::Normal(_) | std::path::Component::CurDir
            )
          }),
          false => source.starts_with(&base) && !path.is_symlink(),
        };
        ensure!(
          inside && source != base && !source.starts_with(&output) && !output.starts_with(&source),
          "Invalid resource path: {from}"
        );
        let to: std::path::PathBuf = match item.get("to") {
          Some(to) => expand(
            to.as_str()
              .with_context(|| format!("{key} `to` must be a path"))?,
          )
          .into(),
          None if item.is_object() => from.clone().into(),
          None => source
            .strip_prefix(&root)
            .with_context(|| format!("Invalid resource path: {from}"))?
            .to_owned(),
        };
        // `./` and `.` name the folder itself.
        let to: std::path::PathBuf = to
          .components()
          .filter(|part| *part != std::path::Component::CurDir)
          .collect();
        ensure!(
          to.components()
            .all(|part| matches!(part, std::path::Component::Normal(_))),
          "{key} `to` must stay inside the app: {}",
          to.display()
        );
        let filter = list_of(&item["filter"]);
        let filter = filter
          .iter()
          .map(|rule| {
            let rule = rule
              .as_str()
              .with_context(|| format!("{key} `filter` must be globs"))?;
            Ok(match rule.strip_prefix('!') {
              Some(rule) => (rule, false),
              None => (rule, true),
            })
          })
          .collect::<Result<Vec<_>>>()?;
        // A filter that starts with an exclusion takes all other files.
        let rest = filter.first().is_none_or(|(_, include)| !include);
        let mut pending = vec![(source, to, String::new())];
        while let Some((source, to, path)) = pending.pop() {
          if to.components().any(|part| part.as_os_str() == ".git") {
            continue;
          }
          if fs::symlink_metadata(&source)?.is_dir() {
            for entry in fs::read_dir(&source)? {
              let entry = entry?;
              let name = entry.file_name();
              let path = match path.as_str() {
                "" => name.to_string_lossy().into_owned(),
                path => format!("{path}/{}", name.to_string_lossy()),
              };
              pending.push((entry.path(), to.join(name), path));
            }
            if !filter.is_empty() || to.as_os_str().is_empty() {
              continue;
            }
          } else if !path.is_empty()
            && !filter
              .iter()
              .rev()
              .find(|(rule, _)| {
                crate::bundler::glob(rule.as_bytes(), path.as_bytes())
                  || crate::bundler::glob(format!("{rule}/**").as_bytes(), path.as_bytes())
              })
              .map_or(rest, |(_, include)| *include)
          {
            continue;
          }
          copies.push((source, to, beside));
        }
      }
    }
  }
  copies.sort_unstable();
  copies.dedup();
  let stage = tempfile::Builder::new()
    .prefix(".omapp-build-")
    .tempdir_in(out.parent().unwrap())?;
  let app_directory = stage.path().join(format!("{product_name}.app"));
  let assets = if target.platform == "macos" {
    app_directory.join("Contents/Resources")
  } else {
    stage.path().to_owned()
  };
  fs::create_dir_all(&assets)?;
  let mut bytes = omapp_runtime::bundle::write(&assets.join("app.bundle"), files)?;
  fs::write(stage.path().join(".omapp-build"), b"1")?;
  let executable = if target.platform == "macos" {
    app_directory.join("Contents/MacOS").join(&executable_name)
  } else {
    stage.path().join(&executable_name)
  };
  fs::create_dir_all(executable.parent().unwrap())?;
  if target.platform == "macos" {
    let mac = &package["mac"];
    let short_version = version.split(['-', '+']).next().unwrap();
    let mut info = serde_json::json!({
      "CFBundleExecutable": name,
      "CFBundleIdentifier": identifier,
      "CFBundleName": product_name,
      "CFBundleDisplayName": product_name,
      "CFBundlePackageType": "APPL",
      "CFBundleVersion": short_version,
      "CFBundleShortVersionString": short_version,
      "LSMinimumSystemVersion": mac.get("minimumSystemVersion").unwrap_or(&"13.0".into()),
      "NSHighResolutionCapable": true,
      "LSEnvironment": {"MallocSpaceEfficient": "1"},
    });
    if let Some(icon) = mac.get("icon") {
      let icon = base.join(
        icon
          .as_str()
          .context("package.json mac.icon must be a string")?,
      );
      let output = assets.join("icon.icns");
      match icon.extension().and_then(|extension| extension.to_str()) {
        Some("icns") => {
          bytes += fs::copy(&icon, &output)
            .with_context(|| format!("Cannot copy {}", icon.display()))?
            as usize;
        }
        // Like electron-builder, a PNG becomes an .icns file, here with the sips and iconutil tools of macOS.
        Some("png") => {
          ensure!(
            cfg!(target_os = "macos"),
            "A PNG mac.icon needs a macOS build machine. Use an .icns file: {}",
            icon.display()
          );
          let png = fs::read(&icon).with_context(|| format!("Cannot read {}", icon.display()))?;
          ensure!(
            png.starts_with(b"\x89PNG\r\n\x1a\n") && png.len() >= 24,
            "Invalid PNG: {}",
            icon.display()
          );
          let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
          let folder = tempfile::tempdir()?;
          let set = folder.path().join("icon.iconset");
          fs::create_dir(&set)?;
          // An icon set has sizes from 16 to 512 points, at 1x and 2x. Sizes above the PNG would only be blurred.
          for size in [16, 32, 128, 256, 512] {
            for (scale, suffix) in [(1, ""), (2, "@2x")] {
              let pixels = size * scale;
              if pixels > width.max(16) {
                continue;
              }
              let status = std::process::Command::new("sips")
                .args([
                  "-s",
                  "format",
                  "png",
                  "-z",
                  &pixels.to_string(),
                  &pixels.to_string(),
                ])
                .arg(&icon)
                .arg("--out")
                .arg(set.join(format!("icon_{size}x{size}{suffix}.png")))
                .stdout(std::process::Stdio::null())
                .status()
                .context("Cannot start sips")?;
              ensure!(status.success(), "sips could not resize {}", icon.display());
            }
          }
          let status = std::process::Command::new("iconutil")
            .args(["-c", "icns"])
            .arg(&set)
            .arg("-o")
            .arg(&output)
            .status()
            .context("Cannot start iconutil")?;
          ensure!(
            status.success(),
            "iconutil could not convert {}",
            icon.display()
          );
          bytes += fs::metadata(&output)?.len() as usize;
        }
        _ => bail!(
          "package.json mac.icon must be an .icns or .png file: {}",
          icon.display()
        ),
      }
      info["CFBundleIconFile"] = "icon".into();
    }
    // The keys of electron-builder: `protocols` and `fileAssociations` take an object or an array of them.
    let protocols = list_of(&package["protocols"]);
    if !protocols.is_empty() {
      info["CFBundleURLTypes"] = protocols
        .iter()
        .map(|protocol| {
          serde_json::json!({
            "CFBundleURLName": protocol.get("name").unwrap_or(&product_name.as_str().into()),
            "CFBundleURLSchemes": list_of(&protocol["schemes"]),
            "CFBundleTypeRole": protocol.get("role").unwrap_or(&"Editor".into()),
          })
        })
        .collect();
    }
    let associations = list_of(&package["fileAssociations"]);
    if !associations.is_empty() {
      info["CFBundleDocumentTypes"] = associations
        .iter()
        .map(|association| {
          let extensions: Vec<_> = list_of(&association["ext"])
            .iter()
            .filter_map(|extension| extension.as_str())
            .map(|extension| extension.trim_start_matches('.').to_owned())
            .collect();
          serde_json::json!({
            "CFBundleTypeExtensions": extensions,
            "CFBundleTypeName": association
              .get("name")
              .cloned()
              .unwrap_or_else(|| extensions.first().cloned().unwrap_or_default().into()),
            "CFBundleTypeRole": association.get("role").unwrap_or(&"Editor".into()),
            "LSHandlerRank": association.get("rank").unwrap_or(&"Default".into()),
          })
        })
        .collect();
    }
    match mac.get("extendInfo") {
      Some(serde_json::Value::Object(extra)) => {
        for (key, value) in extra {
          info[key] = value.clone();
        }
      }
      None => {}
      _ => anyhow::bail!("package.json mac.extendInfo must be an object"),
    }
    let mut source = String::from(
      r#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0">"#,
    );
    plist(&info, &mut source)?;
    source.push_str("</plist>");
    fs::write(app_directory.join("Contents/Info.plist"), source)?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(
      executable.strip_prefix(stage.path())?,
      stage.path().join(&executable_name),
    )?;
  }
  // The folder can be moved, so `Exec` and `Icon` are names. An installer makes them paths.
  if target.platform == "linux" {
    let linux = &package["linux"];
    let mut entry = format!(
      "[Desktop Entry]\nType=Application\nName={product_name}\nExec={name} %U\nStartupWMClass={name}\nCategories={};\n",
      linux["category"].as_str().unwrap_or("Utility"),
    );
    if let Some(icon) = linux.get("icon") {
      let icon = base.join(
        icon
          .as_str()
          .context("package.json linux.icon must be a string")?,
      );
      let extension = icon.extension().and_then(|extension| extension.to_str());
      anyhow::ensure!(
        matches!(extension, Some("png" | "svg")),
        "package.json linux.icon must be a .png or .svg file: {}",
        icon.display()
      );
      bytes += fs::copy(&icon, assets.join(format!("{name}.{}", extension.unwrap())))
        .with_context(|| format!("Cannot copy {}", icon.display()))? as usize;
      entry += &format!("Icon={name}\n");
    }
    let schemes = list_of(&package["protocols"]);
    let schemes = schemes
      .iter()
      .flat_map(|protocol| list_of(&protocol["schemes"]))
      .filter_map(|scheme| Some(format!("x-scheme-handler/{}", scheme.as_str()?)));
    let types = list_of(&package["fileAssociations"]);
    let types = types
      .iter()
      .filter_map(|association| Some(association["mimeType"].as_str()?.to_owned()));
    let types: Vec<_> = schemes.chain(types).collect();
    if !types.is_empty() {
      entry += &format!("MimeType={};\n", types.join(";"));
    }
    bytes += entry.len();
    fs::write(assets.join(format!("{name}.desktop")), entry)?;
  }
  bytes += fs::copy(app_binary.unwrap_or(runtime), &executable).context(
    "Cannot copy the runtime. Build the workspace first with cargo build --workspace --release.",
  )? as usize;
  // Explorer and the taskbar show the icon and the version info of the executable.
  if target.platform == "windows" {
    let icon = match package["win"].get("icon") {
      Some(icon) => {
        let icon = base.join(
          icon
            .as_str()
            .context("package.json win.icon must be a string")?,
        );
        ensure!(
          (icon.extension()).is_some_and(|extension| extension.eq_ignore_ascii_case("ico")),
          "package.json win.icon must be an .ico file: {}",
          icon.display()
        );
        Some(fs::read(&icon).with_context(|| format!("Cannot read {}", icon.display()))?)
      }
      None => None,
    };
    let mut exe = fs::read(&executable)?;
    let size = exe.len();
    let mut strings = vec![
      ("FileDescription", product_name.as_str()),
      ("FileVersion", version.as_str()),
      ("InternalName", name.as_str()),
      ("OriginalFilename", executable_name.as_str()),
      ("ProductName", product_name.as_str()),
      ("ProductVersion", version.as_str()),
    ];
    if let Some(copyright) = package["copyright"].as_str() {
      strings.push(("LegalCopyright", copyright));
    }
    // `OMAPP_RUNTIME` can name a launcher that is not an executable.
    if exe.starts_with(b"MZ") {
      crate::pe::set_resources(&mut exe, icon.as_deref(), &version, &strings)?;
      bytes += exe.len() - size;
      fs::write(&executable, exe)?;
    }
  }
  #[cfg(unix)]
  if target.platform != "windows" {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o755))?;
  }
  let libraries = if target.platform == "macos" {
    app_directory.join("Contents/Frameworks")
  } else {
    stage.path().to_owned()
  };
  fs::create_dir_all(&libraries)?;
  let folder = runtime.canonicalize()?;
  let mut shipped = Vec::new();
  // Web views can come from packages that the bundler doesn't check, so the library ships when it exists.
  if let Some(name) = omapp_runtime::native::webview_library(target.platform)
    && (webview || folder.with_file_name(name).is_file())
  {
    shipped.push((folder.with_file_name(name), name, Some("The system web views need the web view library next to the runtime. Build the workspace first with cargo build --workspace --release.")));
  }
  if let Some(name) = webgpu {
    shipped.push((folder.with_file_name(name), name, Some("The webgpu feature needs the WebGPU library next to the runtime. Build the workspace first with cargo build --workspace --release.")));
  }
  for name in media {
    shipped.push((folder.with_file_name(name), name, (name != "FFmpeg.LICENSE").then_some("The media feature needs FFmpeg next to the runtime. Build the workspace first with cargo build --workspace --release.")));
  }
  for name in terminal.into_iter().flatten() {
    shipped.push((folder.with_file_name(name), name, (name != omapp_runtime::terminal::LICENSE).then_some("The terminal feature needs the terminal library next to the runtime. Run bash scripts/build-ghostty.sh, then cargo build --workspace --release.")));
  }
  for (source, name, context) in &shipped {
    if let Some(context) = context {
      target.validate_binary(source).context(*context)?;
    }
    // `Contents/Frameworks` of a signed app holds only code, so the licenses go to `Contents/Resources`.
    let destination = if name.ends_with(".LICENSE") {
      assets.join(name)
    } else {
      libraries.join(name)
    };
    ensure!(!destination.exists(), "{name} conflicts with a build file");
    bytes += fs::copy(source, destination)? as usize;
  }
  let beside_assets = if target.platform == "macos" {
    app_directory.join("Contents")
  } else {
    assets.clone()
  };
  for (source, relative, beside) in copies {
    let destination = if beside { &beside_assets } else { &assets }.join(&relative);
    let kind = fs::symlink_metadata(&source)?.file_type();
    ensure!(
      kind.is_file() || kind.is_dir(),
      "App files must be regular files or directories: {}",
      source.display()
    );
    ensure!(
      relative
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| !name.contains('\\')),
      "App file names must be UTF-8 without backslashes: {}",
      source.display()
    );
    ensure!(
      !files.contains_key(relative.to_string_lossy().replace('\\', "/").as_str())
        && !(target.platform == "windows"
          && relative.to_str().is_some_and(|name| {
            shipped
              .iter()
              .any(|(_, library, _)| name.eq_ignore_ascii_case(library))
          }))
        && relative != Path::new(&executable_name)
        && !matches!(
          relative.to_str(),
          Some("app.bundle" | "native.json" | "assets.json" | "package.json" | ".omapp-build")
        )
        && (!destination.try_exists()? || (kind.is_dir() && destination.is_dir())),
      "App file conflicts with a build file: {}",
      relative.display()
    );
    if kind.is_dir() {
      fs::create_dir_all(&destination)?;
    } else {
      fs::create_dir_all(destination.parent().unwrap())?;
      bytes += fs::copy(&source, &destination)
        .with_context(|| format!("Cannot copy {}", source.display()))? as usize;
    }
  }
  // Windows has no executable mode, so a build for macOS or Linux on Windows also writes a zip that keeps it.
  if cfg!(windows) && target.platform != "windows" {
    let archive = stage.path().join(format!("{product_name}.zip"));
    ensure!(!archive.exists(), "ZIP name conflicts with a build file");
    let mut zip = zip::ZipWriter::new(fs::File::create(&archive)?);
    let mut directories = vec![if target.platform == "macos" {
      app_directory
    } else {
      stage.path().to_owned()
    }];
    while let Some(directory) = directories.pop() {
      let mut entries = fs::read_dir(directory)?.collect::<std::io::Result<Vec<_>>>()?;
      entries.sort_by_key(fs::DirEntry::file_name);
      for entry in entries {
        let path = entry.path();
        if path == archive || path == stage.path().join(".omapp-build") {
          continue;
        }
        let relative = path
          .strip_prefix(stage.path())?
          .to_string_lossy()
          .replace('\\', "/");
        let metadata = entry.metadata()?;
        let options = zip::write::SimpleFileOptions::default()
          .system(zip::System::Unix)
          .compression_method(zip::CompressionMethod::Deflated)
          .large_file(metadata.len() >= u32::MAX as u64);
        let options = options.unix_permissions(if metadata.is_dir() || path == executable {
          0o755
        } else {
          0o644
        });
        if metadata.is_dir() {
          zip.add_directory(format!("{relative}/"), options)?;
          directories.push(path);
        } else {
          zip.start_file(relative, options)?;
          std::io::copy(&mut fs::File::open(path)?, &mut zip)?;
        }
      }
    }
    zip.finish()?;
  }
  replace_build(out, stage.path(), |stage| fs::rename(stage, out))?;
  Ok(bytes)
}

fn marked_build(path: &Path) -> Result<bool> {
  match path.join(".omapp-build").symlink_metadata() {
    Ok(marker) => {
      ensure!(
        marker.is_file(),
        "Invalid build marker in {}",
        path.display()
      );
      Ok(true)
    }
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
    Err(error) => Err(error.into()),
  }
}

fn replace_build(
  out: &Path,
  stage: &Path,
  install: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<()> {
  if !out.try_exists()? {
    return Ok(install(stage)?);
  }
  // Explicit targets can be the only builds in dist before the first default build.
  ensure!(
    out.symlink_metadata()?.is_dir(),
    "Expected an output directory: {}",
    out.display()
  );
  let marked = marked_build(out)?;
  let mut targets = Vec::new();
  for entry in fs::read_dir(out)? {
    let entry = entry?;
    let name = entry.file_name();
    if name
      .to_str()
      .and_then(|name| name.split_once('-'))
      .is_some_and(|(platform, arch)| BuildTarget::new(platform, arch).is_ok())
      && entry.file_type()?.is_dir()
      && marked_build(&entry.path())?
    {
      ensure!(
        !stage.join(&name).try_exists()?,
        "Build output conflicts with target: {}",
        entry.path().display()
      );
      targets.push(name);
    } else {
      ensure!(
        marked,
        "Output directory is not an omapp build: {}",
        out.display()
      );
    }
  }
  let backup = tempfile::Builder::new()
    .prefix(".omapp-build-")
    .tempdir_in(out.parent().context("Missing output parent")?)?;
  let previous = backup.path().join("previous");
  fs::rename(out, &previous)?;
  if let Err(error) = install(stage) {
    if let Err(restore) = fs::rename(&previous, out) {
      let _ = backup.keep();
      return Err(error).with_context(|| {
        format!(
          "Could not restore the previous build ({restore}). It is saved in {}",
          previous.display()
        )
      });
    }
    return Err(error.into());
  }
  for name in targets {
    let saved = previous.join(&name);
    if let Err(error) = fs::rename(&saved, out.join(name)) {
      let _ = backup.keep();
      return Err(error)
        .with_context(|| format!("Could not restore the target saved in {}", saved.display()));
    }
  }
  Ok(())
}

// Signs a macOS app with `codesign`: each Mach-O file in it first, then the app. The identity is `mac.identity` of
// package.json, else `CSC_NAME`, else `-` for an ad-hoc signature, which Apple silicon needs to run the app. A real
// identity also gets the hardened runtime, unless `mac.hardenedRuntime` is false, and a secure timestamp. With
// `notarize`, a keychain profile of `notarytool store-credentials`, Apple notarizes the app and `stapler` staples the
// ticket to it. With `dmg`, the build also writes `<productName>.dmg` with `hdiutil`.
pub fn sign_mac(
  out: &Path,
  root: &Path,
  target: BuildTarget,
  dmg: bool,
  notarize: Option<&str>,
) -> Result<()> {
  let app = fs::read_dir(out)?
    .flatten()
    .map(|entry| entry.path())
    .find(|path| path.extension().is_some_and(|extension| extension == "app"))
    .context("Missing the app of the build")?;
  let manifest = root
    .ancestors()
    .map(|directory| directory.join("package.json"))
    .find(|path| path.is_file());
  let package: serde_json::Value = match &manifest {
    Some(manifest) => serde_json::from_str(crate::unmarked(&fs::read_to_string(manifest)?))?,
    None => serde_json::Value::Null,
  };
  let mac = &package["mac"];
  let identity = match mac.get("identity") {
    Some(identity) => identity
      .as_str()
      .context("package.json mac.identity must be a string")?
      .to_owned(),
    None => std::env::var("CSC_NAME").unwrap_or_else(|_| "-".into()),
  };
  let adhoc = identity == "-";
  ensure!(
    notarize.is_none() || !adhoc,
    "--notarize needs a signing identity in package.json mac.identity or CSC_NAME"
  );
  if !cfg!(target_os = "macos") {
    ensure!(
      adhoc && !dmg,
      "Signing and --dmg need a macOS build machine, with codesign and hdiutil"
    );
    eprintln!("omapp: warning: the app is not signed: codesign runs only on macOS");
    return Ok(());
  }
  let run = |command: &mut std::process::Command| -> Result<()> {
    let output = command
      .output()
      .with_context(|| format!("Cannot run {command:?}"))?;
    ensure!(
      output.status.success(),
      "{command:?} failed: {}",
      String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
  };
  let sign = |path: &Path, entitlements: Option<&Path>| -> Result<()> {
    let mut command = std::process::Command::new("codesign");
    command.args(["--force", "--sign", &identity]);
    if !adhoc {
      command.arg("--timestamp");
      if mac["hardenedRuntime"] != false {
        command.args(["--options", "runtime"]);
      }
    }
    if let Some(entitlements) = entitlements {
      command.arg("--entitlements").arg(entitlements);
    }
    run(command.arg(path))
  };
  // Nested code must be signed before the code that contains it, so the deepest files go first.
  // The signature of the app is the one of its executable, which the link in the output folder names.
  let main = fs::read_dir(out)?
    .flatten()
    .find_map(|entry| Some(out.join(fs::read_link(entry.path()).ok()?)));
  let mut nested = Vec::new();
  let mut folders = vec![
    app.join("Contents/Frameworks"),
    app.join("Contents/Resources"),
    app.join("Contents/MacOS"),
  ];
  while let Some(folder) = folders.pop() {
    for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
      let path = entry.path();
      let kind = entry.file_type()?;
      if kind.is_dir() {
        folders.push(path);
      } else if kind.is_file() && Some(&path) != main.as_ref() {
        let mut magic = [0; 4];
        if std::io::Read::read_exact(&mut fs::File::open(&path)?, &mut magic).is_ok()
          && matches!(
            u32::from_be_bytes(magic),
            0xfeed_facf | 0xcffa_edfe | 0xfeed_face | 0xcefa_edfe | 0xcafe_babe | 0xbeba_feca
          )
        {
          nested.push(path);
        }
      }
    }
  }
  nested.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
  let result = (|| -> Result<()> {
    for path in &nested {
      sign(path, None)?;
    }
    // LightJS needs an entitlement for its JIT in the hardened runtime. It maps code with `MAP_JIT` on arm64 and with
    // `mprotect` on x64. Addons from the bundle load from a file that the app writes, so they need no library validation.
    let entitlements = match mac.get("entitlements") {
      Some(path) => Some(
        manifest
          .as_deref()
          .and_then(Path::parent)
          .unwrap_or(root)
          .join(
            path
              .as_str()
              .context("package.json mac.entitlements must be a string")?,
          ),
      ),
      None if !adhoc => {
        let path = out.join(".omapp-entitlements.plist");
        // The hardened runtime gives the microphone only with its entitlement.
        let microphone = match mac["extendInfo"]["NSMicrophoneUsageDescription"].is_null() {
          true => "",
          false => "<key>com.apple.security.device.audio-input</key><true/>",
        };
        let jit = match target.arch {
          "x64" => "allow-unsigned-executable-memory",
          _ => "allow-jit",
        };
        fs::write(
          &path,
          format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>com.apple.security.cs.{jit}</key><true/><key>com.apple.security.cs.disable-library-validation</key><true/>{microphone}</dict></plist>"#
          ),
        )?;
        Some(path)
      }
      None => None,
    };
    let signed = sign(&app, entitlements.as_deref());
    if mac.get("entitlements").is_none()
      && let Some(path) = &entitlements
    {
      let _ = fs::remove_file(path);
    }
    signed
  })();
  if let Err(error) = result {
    // Without an identity, a failed ad-hoc signature keeps the signatures of the linker.
    if !adhoc || dmg {
      return Err(error);
    }
    eprintln!("omapp: warning: the app is not signed: {error:#}");
    return Ok(());
  }
  if let Some(profile) = notarize {
    let archive = tempfile::tempdir()?;
    let zip = archive.path().join("app.zip");
    run(
      std::process::Command::new("ditto")
        .args(["-c", "-k", "--keepParent"])
        .arg(&app)
        .arg(&zip),
    )?;
    run(
      std::process::Command::new("xcrun")
        .args(["notarytool", "submit"])
        .arg(&zip)
        .args(["--keychain-profile", profile, "--wait"]),
    )?;
    run(
      std::process::Command::new("xcrun")
        .args(["stapler", "staple"])
        .arg(&app),
    )?;
  }
  if dmg {
    let name = app.file_stem().unwrap().to_string_lossy().into_owned();
    let image = out.join(format!("{name}.dmg"));
    ensure!(!image.exists(), "The DMG name conflicts with a build file");
    let source = tempfile::Builder::new()
      .prefix(".omapp-dmg-")
      .tempdir_in(out.parent().context("Missing output parent")?)?;
    run(
      std::process::Command::new("ditto")
        .arg(&app)
        .arg(source.path().join(app.file_name().unwrap())),
    )?;
    #[cfg(unix)]
    std::os::unix::fs::symlink("/Applications", source.path().join("Applications"))?;
    run(
      std::process::Command::new("hdiutil")
        .args(["create", "-quiet", "-volname", &name, "-srcfolder"])
        .arg(source.path())
        .args(["-ov", "-format", "UDZO"])
        .arg(&image),
    )?;
    if !adhoc {
      sign(&image, None)?;
    }
  }
  Ok(())
}

// The keys of electron-builder like `protocols` and `fileAssociations` take one value or an array.
fn list_of(value: &serde_json::Value) -> Vec<serde_json::Value> {
  match value {
    serde_json::Value::Null => Vec::new(),
    serde_json::Value::Array(items) => items.clone(),
    item => vec![item.clone()],
  }
}

fn plist(value: &serde_json::Value, out: &mut String) -> Result<()> {
  use serde_json::Value;
  match value {
    Value::Null => anyhow::bail!("Info.plist values can't be null"),
    Value::Bool(value) => out.push_str(if *value { "<true/>" } else { "<false/>" }),
    Value::Number(number) if number.is_f64() => out.push_str(&format!("<real>{number}</real>")),
    Value::Number(number) => out.push_str(&format!("<integer>{number}</integer>")),
    Value::String(text) => {
      out.push_str("<string>");
      out.push_str(&omapp_runtime::dom::escape(text));
      out.push_str("</string>");
    }
    Value::Array(items) => {
      out.push_str("<array>");
      for item in items {
        plist(item, out)?;
      }
      out.push_str("</array>");
    }
    Value::Object(entries) => {
      out.push_str("<dict>");
      for (key, value) in entries {
        out.push_str("<key>");
        out.push_str(&omapp_runtime::dom::escape(key));
        out.push_str("</key>");
        plist(value, out)?;
      }
      out.push_str("</dict>");
    }
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::bundler;

  #[test]
  fn package_metadata_names_executables_and_mac_bundles() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime");
    fs::write(&runtime, b"runtime").unwrap();
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt;
      fs::set_permissions(&runtime, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let out = dir.path().join("dist");
    for (package, name, product_name, version, identifier) in [
      (
        serde_json::json!({}),
        "App",
        "App",
        "0.0.0",
        "com.omapp.App",
      ),
      (
        serde_json::json!({"name":"package_name","version":"1.2.3"}),
        "package_name",
        "package_name",
        "1.2.3",
        "com.omapp.package-name",
      ),
      (
        serde_json::json!({"name":"@acme/my-app","version":"1.0.0-Beta"}),
        "acme-my-app",
        "acme-my-app",
        "1.0.0-Beta",
        "com.omapp.acme-my-app",
      ),
      (
        serde_json::json!({"name":"tea_code","productName":"Tea & Code","version":"2.3.4-beta_1","identifier":"dev.tea.Code"}),
        "tea_code",
        "Tea & Code",
        "2.3.4-beta_1",
        "dev.tea.Code",
      ),
    ] {
      let files = BBTreeMap::from([
        ("app.js".into(), String::new()),
        ("package.json".into(), package.to_string()),
      ]);
      package_app(
        &out,
        &files,
        &runtime,
        dir.path(),
        BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
        None,
      )
      .unwrap();
      let filename = if cfg!(windows) {
        format!("{name}.exe")
      } else {
        name.into()
      };
      assert_eq!(fs::read(out.join(&filename)).unwrap(), b"runtime");
      assert!(!out.join(format!("{product_name}.zip")).exists());
      #[cfg(unix)]
      assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(
          &fs::metadata(out.join(&filename)).unwrap().permissions()
        ) & 0o777,
        0o755
      );
      let bundle = omapp_runtime::bundle::read(&out).unwrap();
      assert_eq!(
        omapp_runtime::bundle::Package::parse(Some(&bundle.files["package.json"]))
          .map(|p| (p.name, p.product_name, p.version, p.identifier))
          .unwrap(),
        (
          name.into(),
          product_name.into(),
          version.into(),
          identifier.into()
        )
      );
      #[cfg(target_os = "macos")]
      {
        let app = out.join(format!("{product_name}.app"));
        let plist = fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
        let escaped = omapp_runtime::dom::escape(name);
        assert!(plist.contains(&format!(
          "<key>CFBundleExecutable</key><string>{escaped}</string>"
        )));
        assert!(plist.contains(&format!(
          "<key>CFBundleIdentifier</key><string>{identifier}</string>"
        )));
        let escaped = omapp_runtime::dom::escape(product_name);
        for key in ["CFBundleName", "CFBundleDisplayName"] {
          assert!(plist.contains(&format!("<key>{key}</key><string>{escaped}</string>")));
        }
        let short_version = version.split('-').next().unwrap();
        for key in ["CFBundleShortVersionString", "CFBundleVersion"] {
          assert!(plist.contains(&format!("<key>{key}</key><string>{short_version}</string>")));
        }
        assert!(plist.contains("<key>LSMinimumSystemVersion</key><string>13.0</string>"));
        assert!(omapp_runtime::bundle::read(&app).is_ok());
        let resources = app.join("Contents/Resources");
        assert!(resources.join("app.bundle").is_file());
        assert!(!resources.join("package.json").exists());
      }
    }
  }

  #[test]
  fn linux_builds_write_a_desktop_entry() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime");
    fs::write(&runtime, b"runtime").unwrap();
    fs::write(dir.path().join("tea.png"), b"icon").unwrap();
    fs::write(
      dir.path().join("package.json"),
      serde_json::json!({
        "name": "tea",
        "productName": "Tea",
        "linux": {"icon": "tea.png", "category": "Development"},
        "protocols": {"schemes": ["tea", "tea-dev"]},
        "fileAssociations": [{"ext": "tea", "mimeType": "text/x-tea"}, {"ext": "md"}],
      })
      .to_string(),
    )
    .unwrap();
    let out = dir.path().join("dist");
    package_app(
      &out,
      &BBTreeMap::from([
        ("app.js".into(), String::new()),
        (
          "package.json".into(),
          r#"{"name":"tea","productName":"Tea"}"#.into(),
        ),
      ]),
      &runtime,
      dir.path(),
      BuildTarget::new("linux", std::env::consts::ARCH).unwrap(),
      None,
    )
    .unwrap();
    assert_eq!(fs::read(out.join("tea.png")).unwrap(), b"icon");
    assert_eq!(
      fs::read_to_string(out.join("tea.desktop")).unwrap(),
      "[Desktop Entry]\nType=Application\nName=Tea\nExec=tea %U\nStartupWMClass=tea\nCategories=Development;\nIcon=tea\nMimeType=x-scheme-handler/tea;x-scheme-handler/tea-dev;text/x-tea;\n"
    );
  }

  #[cfg(target_os = "macos")]
  #[test]
  fn info_plist_takes_mac_keys_from_package_json() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime");
    fs::write(&runtime, b"runtime").unwrap();
    fs::write(dir.path().join("icon.icns"), b"icon").unwrap();
    fs::write(
      dir.path().join("package.json"),
      serde_json::json!({
        "productName": "Tea",
        "mac": {
          "icon": "icon.icns",
          "minimumSystemVersion": "14.0",
          "extendInfo": {"LSUIElement": true, "NSCameraUsageDescription": "Scan <codes> & more", "LSApplicationCategoryType": "public.app-category.developer-tools"},
        },
        "protocols": {"name": "Tea link", "schemes": ["tea", "tea-dev"]},
        "fileAssociations": [{"ext": ".tea", "name": "Tea file", "role": "Viewer"}, {"ext": ["md", "markdown"]}],
      })
      .to_string(),
    )
    .unwrap();
    let out = dir.path().join("dist");
    package_app(
      &out,
      &BBTreeMap::from([("app.js".into(), String::new())]),
      &runtime,
      dir.path(),
      BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
      None,
    )
    .unwrap();
    let app = out.join("App.app/Contents");
    assert_eq!(fs::read(app.join("Resources/icon.icns")).unwrap(), b"icon");
    let output = std::process::Command::new("plutil")
      .args(["-convert", "json", "-o", "-"])
      .arg(app.join("Info.plist"))
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    let info: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(info["CFBundleIconFile"], "icon");
    assert_eq!(info["LSMinimumSystemVersion"], "14.0");
    assert_eq!(info["LSUIElement"], true);
    assert_eq!(info["NSCameraUsageDescription"], "Scan <codes> & more");
    assert_eq!(
      info["LSApplicationCategoryType"],
      "public.app-category.developer-tools"
    );
    assert_eq!(
      info["CFBundleURLTypes"],
      serde_json::json!([{"CFBundleURLName": "Tea link", "CFBundleURLSchemes": ["tea", "tea-dev"], "CFBundleTypeRole": "Editor"}])
    );
    assert_eq!(
      info["CFBundleDocumentTypes"],
      serde_json::json!([
        {"CFBundleTypeExtensions": ["tea"], "CFBundleTypeName": "Tea file", "CFBundleTypeRole": "Viewer", "LSHandlerRank": "Default"},
        {"CFBundleTypeExtensions": ["md", "markdown"], "CFBundleTypeName": "md", "CFBundleTypeRole": "Editor", "LSHandlerRank": "Default"},
      ])
    );
    fs::write(
      dir.path().join("package.json"),
      r#"{"mac":{"icon":"icon.gif"}}"#,
    )
    .unwrap();
    let error = package_app(
      &out,
      &BBTreeMap::from([("app.js".into(), String::new())]),
      &runtime,
      dir.path(),
      BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
      None,
    )
    .unwrap_err();
    assert!(error.to_string().contains(".icns"), "{error}");
    fs::copy(
      Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/diffshub/diffshub-avatars/alex.png"),
      dir.path().join("icon.png"),
    )
    .unwrap();
    fs::write(
      dir.path().join("package.json"),
      r#"{"mac":{"icon":"icon.png"}}"#,
    )
    .unwrap();
    package_app(
      &out,
      &BBTreeMap::from([("app.js".into(), String::new())]),
      &runtime,
      dir.path(),
      BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
      None,
    )
    .unwrap();
    let icon = fs::read(out.join("App.app/Contents/Resources/icon.icns")).unwrap();
    // The 256 point icon at 1x is the largest that a 400 pixel PNG gives.
    assert!(
      icon.starts_with(b"icns") && icon.windows(4).any(|kind| kind == b"ic08"),
      "{}",
      icon.len()
    );
  }

  #[test]
  fn resources_can_move_and_filter() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("dist");
    let runtime = std::env::current_exe().unwrap();
    let target = BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap();
    for file in [
      format!("tools/{}/helper", target.arch),
      "tools/skip.map".into(),
      "tools/docs/a.md".into(),
      "tools/docs/b.txt".into(),
    ] {
      let file = dir.path().join(file);
      fs::create_dir_all(file.parent().unwrap()).unwrap();
      fs::write(file, "x").unwrap();
    }
    let store = tempfile::tempdir().unwrap();
    fs::write(store.path().join("linked"), "x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(store.path(), dir.path().join("package")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(store.path(), dir.path().join("package")).unwrap();
    let build = |package: &str| {
      fs::write(dir.path().join("package.json"), package).unwrap();
      let files = BBTreeMap::from([("app.js".into(), String::new())]);
      package_app(&out, &files, &runtime, dir.path(), target, None)
    };
    build(
      r#"{
        "extraResources": [
          "tools/docs/b.txt",
          {"from": "package", "to": "."},
          {"from": "tools/${arch}", "to": "bin", "filter": ["helper"]},
          {"from": "tools", "to": "all", "filter": ["!*.map", "!docs/*.txt"]}
        ],
        "extraFiles": [{"from": "tools/${arch}/helper", "to": "MacOS/helper-tool"}]
      }"#,
    )
    .unwrap();
    let (resources, beside) = if cfg!(target_os = "macos") {
      (
        out.join("App.app/Contents/Resources"),
        out.join("App.app/Contents"),
      )
    } else {
      (out.clone(), out.clone())
    };
    let helper = format!("all/{}/helper", target.arch);
    for (file, exists) in [
      ("tools/docs/b.txt", true),
      ("bin/helper", true),
      ("linked", true),
      (helper.as_str(), true),
      ("all/docs/a.md", true),
      ("all/docs/b.txt", false),
      ("all/skip.map", false),
    ] {
      assert_eq!(resources.join(file).is_file(), exists, "{file}");
    }
    assert!(beside.join("MacOS/helper-tool").is_file());
    let error = build(r#"{"extraResources": [{"from": "tools", "to": "../out"}]}"#).unwrap_err();
    assert!(error.to_string().contains("inside the app"), "{error}");
    for from in [r#""package""#, r#"{"from": "../"}"#] {
      let error = build(&format!(r#"{{"extraResources": [{from}]}}"#)).unwrap_err();
      assert!(error.to_string().contains("Invalid resource"), "{error}");
    }
  }

  #[test]
  fn app_name_falls_back_to_index_title() {
    for (package, html, name, product_name) in [
      (None, None, "App", "App"),
      (None, Some("<h1>Hello</h1>"), "App", "App"),
      (Some("{}"), Some("<title> \n </title>"), "App", "App"),
      (
        None,
        Some("<title>Tea_Code</title>"),
        "Tea_Code",
        "Tea_Code",
      ),
      (
        Some(r#"{"version":"1.2.3"}"#),
        Some("<!-- <title>Wrong</title> --><TITLE> \n Tea&#95;Code \t </TITLE>"),
        "Tea_Code",
        "Tea_Code",
      ),
      (
        Some(r#"{"name":"Package_Name"}"#),
        Some("<title>Tea_Code</title>"),
        "Package_Name",
        "Package_Name",
      ),
      (
        Some(r#"{"productName":"Product_Name","name":"Package_Name"}"#),
        Some("<title>Tea_Code</title>"),
        "Package_Name",
        "Product_Name",
      ),
      (
        Some(r#"{"productName":"Tea Product"}"#),
        Some("<title>Tea_Code</title>"),
        "Tea_Code",
        "Tea Product",
      ),
      (
        Some(r#"{"productName":"Tea Product"}"#),
        None,
        "App",
        "Tea Product",
      ),
      (
        None,
        Some("<title>Three.js · WebGPU</title>"),
        "Three-js-WebGPU",
        "Three.js · WebGPU",
      ),
    ] {
      let dir = tempfile::tempdir().unwrap();
      let entry = dir.path().join("app.js");
      fs::write(&entry, format!("import {{app}} from 'omapp'; if(app.getName() !== '{product_name}') throw Error('App name');")).unwrap();
      if let Some(source) = package {
        fs::write(dir.path().join("package.json"), source).unwrap();
      }
      if let Some(source) = html {
        fs::write(dir.path().join("index.html"), source).unwrap();
      }
      let runtime = dir.path().join("runtime");
      fs::write(&runtime, b"runtime").unwrap();
      for production in [false, true] {
        // Windows can't replace the bundle that the check maps.
        let out = dir.path().join(format!("dist-{production}"));
        let files = bundler::compile(
          &entry,
          bundler::Realm::Main,
          None,
          Default::default(),
          production,
          None,
        )
        .unwrap();
        package_app(
          &out,
          &files,
          &runtime,
          dir.path(),
          BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
          None,
        )
        .unwrap();
        assert!(
          out
            .join(name)
            .with_extension(std::env::consts::EXE_EXTENSION)
            .is_file()
        );
        let bundle = omapp_runtime::bundle::read(&out).unwrap();
        assert_eq!(
          omapp_runtime::desktop::Desktop::load_bundle(bundle, false)
            .unwrap()
            .check()
            .unwrap(),
          0
        );
      }
    }
  }

  #[test]
  fn media_libraries_ship_only_with_the_features() {
    let target = BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime");
    fs::write(&runtime, b"runtime").unwrap();
    let out = dir.path().join("dist");
    let libraries = if cfg!(target_os = "macos") {
      out.join("App.app/Contents/Frameworks")
    } else {
      out.clone()
    };
    let build = |features: &str| {
      let files = BBTreeMap::from([
        ("app.js".into(), String::new()),
        (
          "package.json".into(),
          format!(r#"{{"features":{features}}}"#),
        ),
      ]);
      package_app(&out, &files, &runtime, dir.path(), target, None)
    };
    let error = build(r#"["media"]"#).unwrap_err();
    assert!(error.to_string().contains("FFmpeg"), "{error}");
    let names = [
      omapp_runtime::player::ffmpeg_name(target.platform),
      "FFmpeg.LICENSE",
    ];
    for name in &names {
      fs::copy(
        omapp_runtime::native::library::exe(name)
          .unwrap()
          .with_file_name(name),
        dir.path().join(name),
      )
      .unwrap();
    }
    for (features, shipped) in [
      ("[]", false),
      (r#"["media"]"#, true),
      (r#"["media","-media"]"#, false),
    ] {
      build(features).unwrap();
      for name in &names {
        let folder = if cfg!(target_os = "macos") && name.ends_with(".LICENSE") {
          libraries.with_file_name("Resources")
        } else {
          libraries.clone()
        };
        assert_eq!(folder.join(name).is_file(), shipped, "{features} {name}");
      }
    }
  }

  #[test]
  fn webgpu_library_ships_only_with_the_feature() {
    let target = BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap();
    let Some(name) = omapp_runtime::gpu::library_name(target.platform) else {
      return;
    };
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime");
    fs::write(&runtime, b"runtime").unwrap();
    let out = dir.path().join("dist");
    let libraries = if cfg!(target_os = "macos") {
      out.join("App.app/Contents/Frameworks")
    } else {
      out.clone()
    };
    let build = |features: &str| {
      let files = BBTreeMap::from([
        ("app.js".into(), String::new()),
        (
          "package.json".into(),
          format!(r#"{{"features":{features}}}"#),
        ),
      ]);
      package_app(&out, &files, &runtime, dir.path(), target, None)
    };
    let error = build(r#"["webgpu"]"#).unwrap_err();
    assert!(error.to_string().contains("WebGPU library"), "{error}");
    fs::copy(
      omapp_runtime::native::library::exe(name)
        .unwrap()
        .with_file_name(name),
      dir.path().join(name),
    )
    .unwrap();
    for (features, shipped) in [
      ("[]", false),
      (r#"["webgpu"]"#, true),
      (r#"["*","-webgpu","-media","-terminal"]"#, false),
    ] {
      build(features).unwrap();
      assert_eq!(libraries.join(name).is_file(), shipped, "{features}");
    }
  }

  #[test]
  fn terminal_library_ships_only_with_the_feature() {
    let target = BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime");
    fs::write(&runtime, b"runtime").unwrap();
    let out = dir.path().join("dist");
    let libraries = if cfg!(target_os = "macos") {
      out.join("App.app/Contents/Frameworks")
    } else {
      out.clone()
    };
    let build = |features: &str| {
      let files = BBTreeMap::from([
        ("app.js".into(), String::new()),
        (
          "package.json".into(),
          format!(r#"{{"features":{features}}}"#),
        ),
      ]);
      package_app(&out, &files, &runtime, dir.path(), target, None)
    };
    let error = build(r#"["terminal"]"#).unwrap_err();
    assert!(error.to_string().contains("terminal library"), "{error}");
    let names = [
      omapp_runtime::terminal::library_name(target.platform),
      omapp_runtime::terminal::LICENSE,
    ];
    for name in names {
      fs::copy(
        omapp_runtime::native::library::exe(name)
          .unwrap()
          .with_file_name(name),
        dir.path().join(name),
      )
      .unwrap();
    }
    for (features, shipped) in [("[]", false), (r#"["terminal"]"#, true)] {
      build(features).unwrap();
      for name in names {
        let folder = if cfg!(target_os = "macos") && name.ends_with(".LICENSE") {
          libraries.with_file_name("Resources")
        } else {
          libraries.clone()
        };
        assert_eq!(folder.join(name).is_file(), shipped, "{features} {name}");
      }
    }
  }

  #[test]
  fn builds_of_other_targets_stay_in_the_output() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime");
    fs::write(&runtime, b"runtime").unwrap();
    let out = dir.path().join("dist");
    let host = BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap();
    let files = BBTreeMap::from([("app.js".into(), String::new())]);
    let build = |out: &Path| package_app(out, &files, &runtime, dir.path(), host, None);
    let linux = out.join("linux-x64");
    let windows = out.join("windows-arm64");
    build(&linux).unwrap();
    build(&out).unwrap();
    assert!(omapp_runtime::bundle::read(&linux).is_ok());
    build(&windows).unwrap();
    fs::write(out.join("old.txt"), "old").unwrap();
    build(&out).unwrap();
    for path in [&out, &linux, &windows] {
      assert!(omapp_runtime::bundle::read(path).is_ok());
    }
    assert!(!out.join("old.txt").exists());

    let other = dir.path().join("other");
    build(&other.join("windows-arm64")).unwrap();
    fs::create_dir(other.join("linux-x64")).unwrap();
    assert!(build(&other).is_err());
    assert!(other.join("linux-x64").is_dir());
    assert!(omapp_runtime::bundle::read(&other.join("windows-arm64")).is_ok());
  }

  #[test]
  fn target_conflicts_keep_the_previous_build_or_report_its_location() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("dist");
    let stage = dir.path().join("stage");
    let target = out.join("linux-x64");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join(".omapp-build"), "1").unwrap();
    fs::create_dir(&stage).unwrap();
    fs::write(stage.join("linux-x64"), "conflict").unwrap();
    let error = replace_build(&out, &stage, |_| panic!("must not install")).unwrap_err();
    assert!(error.to_string().contains("conflicts with target"));
    assert!(target.join(".omapp-build").is_file());

    // A file can appear after the conflict check.
    fs::remove_file(stage.join("linux-x64")).unwrap();
    let error = replace_build(&out, &stage, |stage| {
      fs::rename(stage, &out)?;
      fs::write(&target, "busy")
    })
    .unwrap_err();
    assert_eq!(fs::read_to_string(&target).unwrap(), "busy");
    let saved = fs::read_dir(dir.path())
      .unwrap()
      .map(|entry| entry.unwrap().path().join("previous/linux-x64"))
      .find(|path| path.join(".omapp-build").is_file())
      .expect("the target survived");
    assert!(error.to_string().contains(&saved.display().to_string()));
  }

  #[test]
  fn failed_install_restores_the_previous_build_or_reports_its_location() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("dist");
    fs::create_dir(&out).unwrap();
    fs::write(out.join(".omapp-build"), "1").unwrap();
    fs::write(out.join("old"), "previous").unwrap();

    let error = replace_build(&out, dir.path(), |_| {
      Err(std::io::Error::other("install failed"))
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "install failed");
    assert_eq!(fs::read_to_string(out.join("old")).unwrap(), "previous");

    // A concurrent writer can block both the install and the restore.
    let error = replace_build(&out, dir.path(), |_| {
      fs::create_dir(&out)?;
      fs::write(out.join("new"), "busy")?;
      Err(std::io::Error::other("install failed"))
    })
    .unwrap_err();
    assert_eq!(error.root_cause().to_string(), "install failed");
    assert_eq!(fs::read_to_string(out.join("new")).unwrap(), "busy");
    let previous = fs::read_dir(dir.path())
      .unwrap()
      .map(|entry| entry.unwrap().path().join("previous"))
      .find(|path| path.is_dir())
      .expect("the backup survived");
    assert_eq!(
      fs::read_to_string(previous.join("old")).unwrap(),
      "previous"
    );
    assert!(error.to_string().contains(&previous.display().to_string()));
  }

  #[test]
  fn builds_replace_text_files_with_one_binary_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime");
    fs::write(&runtime, b"runtime").unwrap();
    let out = dir.path().join("dist");
    let files = BBTreeMap::from([
      ("app.js".into(), String::new()),
      (
        "page-0.html".into(),
        "<style>body {color:red}</style><body>Hello</body>".into(),
      ),
    ]);
    let assets = if cfg!(target_os = "macos") {
      out.join("App.app/Contents/Resources")
    } else {
      out.clone()
    };
    package_app(
      &out,
      &files,
      &runtime,
      dir.path(),
      BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
      None,
    )
    .unwrap();
    fs::write(assets.join("apps.json"), b"old manifest").unwrap();
    package_app(
      &out,
      &files,
      &runtime,
      dir.path(),
      BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
      None,
    )
    .unwrap();
    assert!(assets.join("app.bundle").is_file());
    assert!(!assets.join("app.js").exists());
    assert!(!assets.join("page-0.html").exists());
    assert!(!assets.join("apps.json").exists());
    assert_eq!(omapp_runtime::bundle::read(&out).unwrap().pages.len(), 1);
  }

  #[test]
  fn package_files_copy_unchanged_and_refresh_on_rebuild() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    fs::create_dir_all(data.join("nested/empty")).unwrap();
    fs::write(data.join("nested/data.bin"), [0, 255, 128]).unwrap();
    fs::create_dir_all(dir.path().join("lib")).unwrap();
    fs::create_dir_all(dir.path().join("public")).unwrap();
    fs::write(dir.path().join("lib/math.bin"), [1, 2]).unwrap();
    fs::write(dir.path().join("lib/skipped.bin"), [3]).unwrap();
    fs::write(dir.path().join("public/skipped.txt"), "x").unwrap();
    fs::write(
      dir.path().join("package.json"),
      r#"{"files":["./lib/math.bin","data"]}"#,
    )
    .unwrap();
    fs::write(
      data.join("static.js"),
      "throw new Error('static file executed')",
    )
    .unwrap();
    let runtime = dir.path().join("runtime");
    fs::write(&runtime, b"runtime").unwrap();
    let out = dir.path().join("dist");
    let files = BBTreeMap::from([("app.js".into(), String::new())]);
    let assets = if cfg!(target_os = "macos") {
      out.join("App.app/Contents/Resources")
    } else {
      out.clone()
    };
    fs::write(data.join("message.txt"), "first").unwrap();
    package_app(
      &out,
      &files,
      &runtime,
      dir.path(),
      BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
      None,
    )
    .unwrap();
    assert_eq!(
      fs::read(assets.join("data/nested/data.bin")).unwrap(),
      [0, 255, 128]
    );
    assert!(assets.join("data/nested/empty").is_dir());
    assert_eq!(fs::read(assets.join("lib/math.bin")).unwrap(), [1, 2]);
    assert!(!assets.join("lib/skipped.bin").exists());
    assert!(!assets.join("public").exists());
    assert!(!assets.join("skipped.txt").exists());
    assert_eq!(fs::read(assets.join("data/message.txt")).unwrap(), b"first");
    assert_eq!(
      fs::read(assets.join("data/static.js")).unwrap(),
      fs::read(data.join("static.js")).unwrap()
    );
    assert!(
      !omapp_runtime::bundle::read(&out)
        .unwrap()
        .files
        .contains_key("data/static.js")
    );

    fs::remove_file(data.join("message.txt")).unwrap();
    fs::write(data.join("new.txt"), "second").unwrap();
    package_app(
      &out,
      &files,
      &runtime,
      dir.path(),
      BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
      None,
    )
    .unwrap();
    assert!(!assets.join("data/message.txt").exists());
    assert_eq!(fs::read(assets.join("data/new.txt")).unwrap(), b"second");
  }

  #[test]
  fn package_files_cannot_replace_build_files_or_contain_output() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    fs::create_dir(&data).unwrap();
    let manifest = dir.path().join("package.json");
    let runtime = dir.path().join("runtime");
    fs::write(&runtime, b"runtime").unwrap();
    let out = dir.path().join("dist");
    let files = BBTreeMap::from([("app.js".into(), String::new())]);
    let executable = if cfg!(windows) { "App.exe" } else { "App" };
    fs::write(&manifest, r#"{"files":["data"]}"#).unwrap();
    package_app(
      &out,
      &files,
      &runtime,
      dir.path(),
      BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
      None,
    )
    .unwrap();
    for name in [
      "app.js",
      "app.bundle",
      "native.json",
      "package.json",
      ".omapp-build",
      executable,
    ] {
      let source = dir.path().join(name);
      fs::write(&source, "conflict").unwrap();
      fs::write(&manifest, format!(r#"{{"files":["{name}"]}}"#)).unwrap();
      let error = package_app(
        &out,
        &files,
        &runtime,
        dir.path(),
        BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
        None,
      )
      .unwrap_err();
      assert!(
        error.to_string().contains("conflicts with a build file"),
        "{error}"
      );
      assert_eq!(fs::read(out.join(executable)).unwrap(), b"runtime");
      assert!(omapp_runtime::bundle::read(&out).is_ok());
      fs::remove_file(source).unwrap();
    }
    fs::write(&manifest, r#"{"files":["data"]}"#).unwrap();
    #[cfg(unix)]
    for name in [
      std::ffi::OsStr::new("..\\..\\escape.txt"),
      std::os::unix::ffi::OsStrExt::from_bytes(b"invalid-\xff.txt"),
    ] {
      let source = data.join(name);
      if fs::write(&source, "escape").is_err() {
        continue;
      }
      let error = package_app(
        &out,
        &files,
        &runtime,
        dir.path(),
        BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
        None,
      )
      .unwrap_err();
      assert!(error.to_string().contains("without backslashes"), "{error}");
      fs::remove_file(source).unwrap();
    }
    let out = data.join("dist");
    for _ in 0..2 {
      package_app(
        &out,
        &files,
        &runtime,
        dir.path(),
        BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
        None,
      )
      .unwrap();
    }
    let assets = if cfg!(target_os = "macos") {
      out.join("App.app/Contents/Resources")
    } else {
      out.clone()
    };
    assert!(assets.join("data").is_dir() && !assets.join("data/dist").exists());
  }

  #[test]
  fn package_files_match_globs_and_exclusions_as_npm() {
    let dir = tempfile::tempdir().unwrap();
    for file in [
      "a.bin",
      "b.txt",
      "lib/l.bin",
      "lib/sub/s.bin",
      "lib/sub/s.txt",
      "lib/sub/sa.bin",
      "data/d.txt",
      "data/secret.txt",
      "data/x/y.txt",
      "sub/a.bin",
      "sub/c.bin",
      "sub/sa.bin",
      "node_modules/m/index.js",
    ] {
      let path = dir.path().join(file);
      fs::create_dir_all(path.parent().unwrap()).unwrap();
      fs::write(path, file).unwrap();
    }
    let runtime = dir.path().join("runtime");
    fs::write(&runtime, b"runtime").unwrap();
    let out = dir.path().join("dist");
    let assets = if cfg!(target_os = "macos") {
      out.join("App.app/Contents/Resources")
    } else {
      out.clone()
    };
    // The results of npm pack 11 for the same files.
    for (patterns, expected) in [
      (
        r#"["*.bin","lib","!lib/sub/*.txt","data/**/*.txt","!data/secret.txt","c.bin"]"#,
        vec![
          "a.bin",
          "data/d.txt",
          "data/x/y.txt",
          "lib/l.bin",
          "lib/sub/s.bin",
          "lib/sub/sa.bin",
        ],
      ),
      (
        r#"["lib","!lib/sub","lib/sub/s.bin"]"#,
        vec!["lib/l.bin", "lib/sub/s.bin"],
      ),
      (
        r#"["!lib/sub","lib"]"#,
        vec![
          "lib/l.bin",
          "lib/sub/s.bin",
          "lib/sub/s.txt",
          "lib/sub/sa.bin",
        ],
      ),
      (
        r#"["lib/*"]"#,
        vec![
          "lib/l.bin",
          "lib/sub/s.bin",
          "lib/sub/s.txt",
          "lib/sub/sa.bin",
        ],
      ),
      (
        r#"["./lib/sub/","/data/x"]"#,
        vec![
          "data/x/y.txt",
          "lib/sub/s.bin",
          "lib/sub/s.txt",
          "lib/sub/sa.bin",
        ],
      ),
      (r#"["data/*.txt"]"#, vec!["data/d.txt", "data/secret.txt"]),
      (r#"["l?b/[ls].bin"]"#, vec!["lib/l.bin"]),
      (
        r#"["data","!**/secret.txt"]"#,
        vec!["data/d.txt", "data/x/y.txt"],
      ),
      (r#"["lib/s*"]"#, vec![]),
      (r#"["s*"]"#, vec!["sub/sa.bin"]),
      (r#"["*/sa.bin"]"#, vec!["sub/sa.bin"]),
      (r#"["**/sa.bin"]"#, vec!["lib/sub/sa.bin", "sub/sa.bin"]),
    ] {
      fs::write(
        dir.path().join("package.json"),
        format!(r#"{{"files":{patterns}}}"#),
      )
      .unwrap();
      package_app(
        &out,
        &BBTreeMap::from([("app.js".into(), String::new())]),
        &runtime,
        dir.path(),
        BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
        None,
      )
      .unwrap();
      let mut found = Vec::new();
      let mut directories = vec![assets.clone()];
      while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory).unwrap() {
          let path = entry.unwrap().path();
          let relative = path
            .strip_prefix(&assets)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
          if path.is_dir() {
            directories.push(path);
          } else if ["a.bin", "b.txt", "lib/", "data/", "sub/"]
            .iter()
            .any(|prefix| relative.starts_with(prefix))
          {
            found.push(relative);
          }
        }
      }
      found.sort();
      assert_eq!(found, expected, "{patterns}");
    }
  }
}
