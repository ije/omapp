use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use object::{Architecture, BinaryFormat, Object, read::macho::FatArch};
use sha2::Digest;
use std::{
  fs,
  io::Read,
  path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildTarget {
  pub platform: &'static str,
  pub arch: &'static str,
}

impl BuildTarget {
  pub fn new(platform: &str, arch: &str) -> Result<Self> {
    Ok(Self {
      platform: match platform {
        "macos" | "darwin" => "macos",
        "linux" => "linux",
        "windows" | "win32" => "windows",
        _ => bail!("Unsupported platform: {platform}. Use macos, linux, or windows."),
      },
      arch: match arch {
        "arm64" | "aarch64" => "arm64",
        "x64" | "x86_64" => "x64",
        _ => bail!("Unsupported architecture: {arch}. Use x64 or arm64."),
      },
    })
  }

  pub fn validate_binary(self, path: &Path) -> Result<()> {
    let data = object::ReadCache::new(
      fs::File::open(path).with_context(|| format!("Cannot read {}", path.display()))?,
    );
    let architecture = if self.arch == "arm64" {
      Architecture::Aarch64
    } else {
      Architecture::X86_64
    };
    let range = match object::FileKind::parse(&data)
      .with_context(|| format!("Invalid native binary: {}", path.display()))?
    {
      object::FileKind::MachOFat32 => object::read::macho::MachOFatFile32::parse(&data)?
        .arches()
        .iter()
        .find(|arch| arch.architecture() == architecture)
        .map(FatArch::file_range),
      object::FileKind::MachOFat64 => object::read::macho::MachOFatFile64::parse(&data)?
        .arches()
        .iter()
        .find(|arch| arch.architecture() == architecture)
        .map(FatArch::file_range),
      _ => Some((0, fs::metadata(path)?.len())),
    }
    .with_context(|| format!("{} has no {} binary", path.display(), self.arch))?;
    let file = object::File::parse(data.range(range.0, range.1))
      .with_context(|| format!("Invalid native binary: {}", path.display()))?;
    let format = match self.platform {
      "macos" => BinaryFormat::MachO,
      "windows" => BinaryFormat::Pe,
      _ => BinaryFormat::Elf,
    };
    ensure!(
      file.format() == format && file.architecture() == architecture,
      "{} does not match {}-{} ({:?}, {:?})",
      path.display(),
      self.platform,
      self.arch,
      file.format(),
      file.architecture()
    );
    Ok(())
  }

  // The runtime of the npm package of this target, at the version of this CLI. The package goes to the cache folder
  // once, after a check of its integrity.
  pub fn fetch_runtime(self) -> Result<PathBuf> {
    let os = match self.platform {
      "macos" => "darwin",
      "windows" => "win32",
      platform => platform,
    };
    let (name, version) = (
      format!("@omapp/{os}-{}", self.arch),
      env!("CARGO_PKG_VERSION"),
    );
    let folder = omapp_runtime::bundle::cache_folder()
      .join("omapp/runtimes")
      .join(format!("{os}-{}@{version}", self.arch));
    let runtime = folder.join(if self.platform == "windows" {
      "bin/omapp-runtime.exe"
    } else {
      "bin/omapp-runtime"
    });
    if runtime.is_file() {
      return Ok(runtime);
    }
    let mut registry = std::env::var("OMAPP_NPM_REGISTRY")
      .or_else(|_| std::env::var("npm_config_registry"))
      .unwrap_or_else(|_| "https://registry.npmjs.org/".into());
    if !registry.ends_with('/') {
      registry.push('/');
    }
    let get = |url: &str| -> Result<Vec<u8>> {
      let parsed = url::Url::parse(url).with_context(|| format!("Invalid URL: {url}"))?;
      if parsed.scheme() == "file" {
        let path = parsed
          .to_file_path()
          .map_err(|_| anyhow::anyhow!("Invalid file URL: {url}"))?;
        fs::read(&path).with_context(|| format!("Cannot read {}", path.display()))
      } else {
        omapp_runtime::download(url)
      }
    };
    eprintln!("omapp: fetching {name}@{version} from {registry}");
    let metadata: serde_json::Value =
      serde_json::from_slice(&get(&format!("{registry}{}", name.replace('/', "%2f")))?)
        .with_context(|| format!("Invalid metadata of {name} from {registry}"))?;
    let dist = &metadata["versions"][version]["dist"];
    let tarball = dist["tarball"]
      .as_str()
      .with_context(|| format!("{name}@{version} is not in the registry {registry}"))?;
    let expected = dist["integrity"]
      .as_str()
      .and_then(|integrity| {
        integrity
          .split_whitespace()
          .find_map(|hash| hash.strip_prefix("sha512-"))
      })
      .with_context(|| format!("{name}@{version} has no sha512 integrity in {registry}"))?;
    let bytes = get(tarball)?;
    ensure!(
      base64::engine::general_purpose::STANDARD.encode(sha2::Sha512::digest(&bytes)) == expected,
      "{tarball} does not match the integrity of {name}@{version}"
    );
    let parent = folder.parent().context("Missing cache folder")?;
    fs::create_dir_all(parent)?;
    let unpacked = tempfile::tempdir_in(parent)?;
    let mut tar = Vec::new();
    flate2::read::GzDecoder::new(bytes.as_slice())
      .read_to_end(&mut tar)
      .with_context(|| format!("Invalid package {tarball}"))?;
    // An npm package is a ustar archive with the files in `package/`.
    let mut at = 0;
    while at + 512 <= tar.len() && tar[at] != 0 {
      let header = &tar[at..at + 512];
      let text = |range: std::ops::Range<usize>| {
        let field = &header[range];
        String::from_utf8_lossy(
          &field[..field
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(field.len())],
        )
        .into_owned()
      };
      let octal = |range| u64::from_str_radix(text(range).trim(), 8).unwrap_or(0);
      let size = octal(124..136) as usize;
      let prefix = text(345..500);
      let path = match prefix.is_empty() {
        true => text(0..100),
        false => format!("{prefix}/{}", text(0..100)),
      };
      let body = tar
        .get(at + 512..at + 512 + size)
        .with_context(|| format!("Invalid package {tarball}"))?;
      at += 512 + size.div_ceil(512) * 512;
      let relative = Path::new(&path);
      let relative = relative.strip_prefix("package").unwrap_or(relative);
      ensure!(
        relative
          .components()
          .all(|part| matches!(part, std::path::Component::Normal(_))),
        "Invalid path {path} in {tarball}"
      );
      let target = unpacked.path().join(relative);
      match header[156] {
        b'0' | 0 => {
          fs::create_dir_all(target.parent().unwrap())?;
          fs::write(&target, body)?;
          #[cfg(unix)]
          {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
              &target,
              fs::Permissions::from_mode(octal(100..108) as u32 & 0o755 | 0o644),
            )?;
          }
        }
        b'5' => fs::create_dir_all(&target)?,
        _ => {}
      }
    }
    // Another build can unpack the same package at the same time. Its copy is the same.
    let unpacked = unpacked.keep();
    if fs::rename(&unpacked, &folder).is_err() {
      let _ = fs::remove_dir_all(&unpacked);
      ensure!(
        runtime.is_file(),
        "Cannot unpack {tarball} to {}",
        folder.display()
      );
    }
    ensure!(runtime.is_file(), "{name}@{version} has no runtime");
    Ok(runtime)
  }
}
