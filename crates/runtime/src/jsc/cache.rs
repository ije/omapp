use super::{JavaScriptCore, Ptr};
use anyhow::{Context, Result, ensure};
use bytes::Bytes;
use sha2::{Digest, Sha256};
use std::{
  cell::RefCell,
  fs,
  io::Write,
  path::{Path, PathBuf},
  ptr,
  time::{Duration, SystemTime},
};

const DAY: Duration = Duration::from_secs(86400);

type Writer = unsafe extern "C" fn(Ptr, *const u8, usize);

pub(crate) struct CompileCache {
  pub directory: PathBuf,
  read_only: bool,
  // The folder that all apps share. Entries that no app used for 30 days go away.
  shared: bool,
  record: unsafe extern "C" fn(Ptr, *const u8, usize, Ptr, Ptr, *mut Ptr, *mut Ptr) -> Ptr,
  finish: unsafe extern "C" fn(Ptr, Ptr, Ptr, Writer),
  pub(super) pending: RefCell<Vec<(PathBuf, Ptr)>>,
}

impl CompileCache {
  pub fn open(root: &Path, read_only: bool) -> Result<Self> {
    let (library, path) = super::LIBRARY.get().context("Missing JavaScriptCore")?;
    let record = unsafe { *library.get(b"JSEvaluateScriptLatin1WithRecording\0")? };
    let finish = unsafe { *library.get(b"JSCommitScriptBytecode\0")? };
    let build = path
      .metadata()?
      .modified()?
      .duration_since(std::time::UNIX_EPOCH)?
      .as_nanos();
    let directory = std::path::absolute(root)?.join(format!(
      "omapp-{}-{}-{build:x}",
      std::env::consts::ARCH,
      super::RUNTIME_SCRIPTS
    ));
    if !read_only {
      let mut builder = fs::DirBuilder::new();
      #[cfg(unix)]
      std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
      builder.recursive(true).create(&directory)?;
    }
    let meta = directory.symlink_metadata()?;
    ensure!(meta.is_dir(), "Invalid compile cache directory");
    #[cfg(unix)]
    {
      use std::os::unix::fs::MetadataExt;
      ensure!(
        meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o022 == 0,
        "Unsafe compile cache directory"
      );
    }
    Ok(Self {
      directory,
      read_only,
      shared: false,
      record,
      finish,
      pending: RefCell::default(),
    })
  }

  // Only for bundled ASCII sources that the VM keeps alive.
  pub(super) fn evaluate(
    &self,
    api: &JavaScriptCore,
    ctx: Ptr,
    origin: &str,
    source: &[u8],
    (this, url): (Ptr, Ptr),
    exception: *mut Ptr,
  ) -> Ptr {
    let key: [u8; 32] = Sha256::new()
      .chain_update(origin)
      .chain_update([0])
      .chain_update(source)
      .finalize()
      .into();
    // Contexts in the same VM can run the same script. Keep one mapping per script.
    let cached = api.bytecode.borrow().get(&key).cloned();
    if let Some(code) = cached {
      return unsafe { api.evaluate_latin1(ctx, source, this, url, &code, exception) };
    }
    let mut name = String::with_capacity(64);
    for byte in key {
      use std::fmt::Write;
      let _ = write!(name, "{byte:02x}");
    }
    let path = self.directory.join(name);
    // Published files are immutable. A new writer replaces the directory entry atomically.
    if let Ok(file) = fs::File::open(&path)
      && let Ok(map) = unsafe { memmap2::Mmap::map(&file) }
      && map.len() > 32
    {
      let (code, checksum) = map.split_at(map.len() - 32);
      if Sha256::digest(code).as_slice() == checksum {
        // The time of the file shows its last use, to the day.
        if self.shared
          && file
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > DAY))
        {
          let _ = file.set_modified(SystemTime::now());
        }
        let len = code.len();
        let code = Bytes::from_owner(map).slice(..len);
        api.bytecode.borrow_mut().insert(key, code.clone());
        return unsafe { api.evaluate_latin1(ctx, source, this, url, &code, exception) };
      }
    }
    if self.read_only {
      return unsafe { api.evaluate_latin1(ctx, source, this, url, &[], exception) };
    }
    let mut handle = ptr::null_mut();
    let result = unsafe {
      (self.record)(
        ctx,
        source.as_ptr(),
        source.len(),
        this,
        url,
        &mut handle,
        exception,
      )
    };
    self.pending.borrow_mut().push((path, handle));
    result
  }

  pub fn flush(&self, api: &JavaScriptCore) {
    // JSCommitScriptBytecode consumes the source provider and calls this once while its bytes live.
    unsafe extern "C" fn publish(path: Ptr, data: *const u8, size: usize) {
      let path = unsafe { &*path.cast::<PathBuf>() };
      let code = unsafe { std::slice::from_raw_parts(data, size) };
      if let Some(dir) = path.parent()
        && let Ok(mut file) = tempfile::NamedTempFile::new_in(dir)
        && file.write_all(code).is_ok()
        && file.write_all(&Sha256::digest(code)).is_ok()
      {
        let _ = file.persist(path);
      }
    }
    let pending = self.pending.take();
    let wrote = !pending.is_empty();
    for (mut path, handle) in pending {
      unsafe { (self.finish)(api.group, handle, ptr::from_mut(&mut path).cast(), publish) };
    }
    // New files came, so remove the files of old app versions and old engine builds.
    if wrote
      && self.shared
      && let Some(old) = SystemTime::now().checked_sub(30 * DAY)
      && let Some(builds) = self
        .directory
        .parent()
        .and_then(|root| fs::read_dir(root).ok())
    {
      for build in builds.flatten() {
        let Ok(files) = fs::read_dir(build.path()) else {
          continue;
        };
        for file in files.flatten() {
          if file
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| at < old)
          {
            let _ = fs::remove_file(file.path());
          }
        }
        // This removes only an empty folder.
        let _ = fs::remove_dir(build.path());
      }
    }
  }
}

impl JavaScriptCore {
  pub(crate) fn cache_bundle(&self) -> bool {
    self
      .bundled
      .get_or_init(|| {
        if self.aot.is_some()
          || std::env::var_os("NODE_DISABLE_COMPILE_CACHE").is_some_and(|v| v == "1")
        {
          return None;
        }
        let mut cache =
          CompileCache::open(&crate::bundle::cache_folder().join("omapp/bytecode"), false).ok()?;
        cache.shared = true;
        Some(cache)
      })
      .is_some()
  }

  pub(super) fn bundle_cache(&self) -> Option<&CompileCache> {
    self.bundled.get().and_then(Option::as_ref)
  }
}
