use super::{SIGNALS, bytes, system};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
  collections::HashMap,
  fs::{self, File, OpenOptions},
  io::{Read, Write},
  path::PathBuf,
  sync::{Arc, Mutex},
  time::{SystemTime, UNIX_EPOCH},
};

fn kind(ty: fs::FileType) -> u32 {
  #[cfg(unix)]
  {
    use std::os::unix::fs::FileTypeExt;
    if ty.is_block_device() {
      return 0o060000;
    }
    if ty.is_char_device() {
      return 0o020000;
    }
    if ty.is_fifo() {
      return 0o010000;
    }
    if ty.is_socket() {
      return 0o140000;
    }
  }
  if ty.is_symlink() {
    0o120000
  } else if ty.is_dir() {
    0o040000
  } else if ty.is_file() {
    0o100000
  } else {
    0
  }
}

// Match the positional Stats fields in node/index.js. Windows reads the device, inode and link count from `file`.
fn stat(meta: &fs::Metadata, file: Option<&File>) -> Value {
  let ms = |time: std::io::Result<SystemTime>| {
    time.ok().map(|time| match time.duration_since(UNIX_EPOCH) {
      Ok(duration) => duration.as_secs_f64() * 1000.,
      Err(error) => error.duration().as_secs_f64() * -1000.,
    })
  };
  #[cfg(unix)]
  {
    use std::os::unix::fs::MetadataExt;
    let _ = file;
    let time = |seconds: i64, nanos: i64| seconds as f64 * 1000. + nanos as f64 / 1e6;
    json!([
      meta.dev(),
      meta.ino(),
      meta.mode(),
      meta.nlink(),
      meta.uid(),
      meta.gid(),
      meta.rdev(),
      meta.size(),
      meta.blksize(),
      meta.blocks(),
      time(meta.atime(), meta.atime_nsec()),
      time(meta.mtime(), meta.mtime_nsec()),
      time(meta.ctime(), meta.ctime_nsec()),
      ms(meta.created())
    ])
  }
  #[cfg(windows)]
  {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::*};
    let mode = kind(meta.file_type())
      | if meta.permissions().readonly() {
        0o444
      } else {
        0o666
      };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let (dev, ino, nlink) = match file {
      Some(file)
        if unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
          .is_ok() =>
      {
        (
          info.dwVolumeSerialNumber,
          u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
          info.nNumberOfLinks,
        )
      }
      _ => (0, 0, 1),
    };
    json!([
      dev,
      ino,
      mode,
      nlink,
      0,
      0,
      0,
      meta.len(),
      4096,
      meta.len().div_ceil(512),
      ms(meta.accessed()),
      ms(meta.modified()),
      ms(meta.modified()),
      ms(meta.created())
    ])
  }
}

// Handles start here, so smaller descriptors are the ones that this process inherited, like fd 3 from a parent.
const FIRST_HANDLE: u64 = 1 << 20;

// Only a descriptor without close-on-exec can come from the parent. The runtime opens its own with the flag, so
// scripts can't use or close them.
#[cfg(unix)]
fn inherited(id: u64) -> bool {
  id < FIRST_HANDLE && unsafe { libc::fcntl(id as libc::c_int, libc::F_GETFD) } == 0
}

#[cfg(unix)]
const SYNC: i32 = libc::O_SYNC;
#[cfg(not(unix))]
const SYNC: i32 = 0;

fn open_options(flag: &Value, fallback: &str, mode: &Value) -> Result<OpenOptions> {
  use libc::{O_APPEND as A, O_CREAT as C, O_EXCL as X, O_RDONLY, O_RDWR, O_TRUNC as T, O_WRONLY};
  let flags = match flag {
    Value::Number(number) => number.as_i64().context("Expected file flags")? as i32,
    _ => match flag.as_str().unwrap_or(fallback) {
      "r" => O_RDONLY,
      "rs" | "sr" => O_RDONLY | SYNC,
      "r+" => O_RDWR,
      "rs+" | "sr+" => O_RDWR | SYNC,
      "w" => T | C | O_WRONLY,
      "wx" | "xw" => T | C | O_WRONLY | X,
      "w+" => T | C | O_RDWR,
      "wx+" | "xw+" => T | C | O_RDWR | X,
      "a" => A | C | O_WRONLY,
      "ax" | "xa" => A | C | O_WRONLY | X,
      "as" | "sa" => A | C | O_WRONLY | SYNC,
      "a+" => A | C | O_RDWR,
      "ax+" | "xa+" => A | C | O_RDWR | X,
      "as+" | "sa+" => A | C | O_RDWR | SYNC,
      flag => bail!("Unsupported file flag: {flag}"),
    },
  };
  let mut options = OpenOptions::new();
  let access = flags & (O_RDONLY | O_WRONLY | O_RDWR);
  options.read(access != O_WRONLY).write(access != O_RDONLY);
  #[cfg(unix)]
  {
    use std::os::unix::fs::OpenOptionsExt;
    options
      .custom_flags(flags & !libc::O_ACCMODE)
      .mode(mode.as_u64().unwrap_or(0o666) as u32);
  }
  #[cfg(not(unix))]
  {
    let _ = mode;
    options
      .append(flags & A != 0)
      .create(flags & C != 0)
      .truncate(flags & T != 0)
      .create_new(flags & X != 0);
  }
  Ok(options)
}

// Windows moves the position of the file also for reads and writes at an offset.
#[cfg(windows)]
fn keep_position(
  mut file: &File,
  run: impl FnOnce() -> std::io::Result<usize>,
) -> std::io::Result<usize> {
  use std::io::Seek;
  let position = file.stream_position();
  let result = run();
  if let Ok(position) = position {
    file.seek(std::io::SeekFrom::Start(position))?;
  }
  result
}

fn read(file: &File, out: &mut [u8], position: Option<u64>) -> std::io::Result<usize> {
  match position {
    #[cfg(unix)]
    Some(position) => std::os::unix::fs::FileExt::read_at(file, out, position),
    #[cfg(windows)]
    Some(position) => keep_position(file, || {
      std::os::windows::fs::FileExt::seek_read(file, out, position)
    }),
    None => (&*file).read(out),
  }
}

#[derive(Default)]
pub(crate) struct Files(Mutex<HashMap<u64, Arc<File>>>);

impl Files {
  fn file(&self, id: &Value) -> Result<Arc<File>> {
    let id = id.as_u64().context("Expected descriptor")?;
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut files = self.0.lock().unwrap();
    if let Some(file) = files.get(&id) {
      return Ok(file.clone());
    }
    #[cfg(unix)]
    if inherited(id) {
      use std::os::fd::FromRawFd;
      let copy = unsafe { libc::fcntl(id as libc::c_int, libc::F_DUPFD_CLOEXEC, 64) };
      if copy >= 0 {
        let file = Arc::new(unsafe { File::from_raw_fd(copy) });
        files.insert(id, file.clone());
        return Ok(file);
      }
    }
    Err(super::bad_file().into())
  }

  // The descriptor of a handle, an inherited descriptor, or -1.
  #[cfg(unix)]
  pub(crate) fn raw(&self, id: u64) -> i32 {
    use std::os::fd::AsRawFd;
    match self.0.lock().unwrap().get(&id) {
      Some(file) => file.as_raw_fd(),
      None if id <= 2 || inherited(id) => id as i32,
      None => -1,
    }
  }

  // The OS handle of a file handle, the index for 0 to 2, or -1.
  #[cfg(windows)]
  pub(crate) fn raw(&self, id: u64) -> i64 {
    use std::os::windows::io::AsRawHandle;
    match self.0.lock().unwrap().get(&id) {
      Some(file) => file.as_raw_handle() as i64,
      None if id <= 2 => id as i64,
      None => -1,
    }
  }

  pub(crate) fn read_into(
    &self,
    id: &Value,
    out: &mut [u8],
    position: Option<u64>,
  ) -> Result<usize> {
    Ok(read(&*self.file(id)?, out, position)?)
  }

  pub(super) fn call(&self, op: &str, args: &Value) -> Result<Value> {
    let path =
      || -> Result<PathBuf> { Ok(PathBuf::from(args[0].as_str().context("Expected path")?)) };
    #[cfg(unix)]
    let cpath = || -> Result<std::ffi::CString> {
      Ok(std::ffi::CString::new(
        args[0].as_str().context("Expected path")?,
      )?)
    };
    let time = |value: &Value| -> Result<SystemTime> {
      let seconds = value.as_f64().context("Expected time")?;
      let offset = std::time::Duration::try_from_secs_f64(seconds.abs())?;
      if seconds < 0. {
        UNIX_EPOCH.checked_sub(offset)
      } else {
        UNIX_EPOCH.checked_add(offset)
      }
      .context("Time is out of range")
    };
    match op {
      "constants" => {
        let errno: HashMap<_, _> = super::ERRNO.iter().copied().collect();
        #[cfg(unix)]
        let dlopen = json!({"RTLD_LAZY":libc::RTLD_LAZY,"RTLD_NOW":libc::RTLD_NOW,"RTLD_GLOBAL":libc::RTLD_GLOBAL,"RTLD_LOCAL":libc::RTLD_LOCAL});
        #[cfg(not(unix))]
        let dlopen = json!({});
        #[cfg_attr(not(unix), expect(unused_mut))]
        let mut fs = vec![
          ("UV_FS_SYMLINK_DIR", 1),
          ("UV_FS_SYMLINK_JUNCTION", 2),
          ("O_RDONLY", libc::O_RDONLY),
          ("O_WRONLY", libc::O_WRONLY),
          ("O_RDWR", libc::O_RDWR),
          ("UV_DIRENT_UNKNOWN", 0),
          ("UV_DIRENT_FILE", 1),
          ("UV_DIRENT_DIR", 2),
          ("UV_DIRENT_LINK", 3),
          ("UV_DIRENT_FIFO", 4),
          ("UV_DIRENT_SOCKET", 5),
          ("UV_DIRENT_CHAR", 6),
          ("UV_DIRENT_BLOCK", 7),
          ("S_IFMT", 0o170000),
          ("S_IFREG", 0o100000),
          ("S_IFDIR", 0o040000),
          ("S_IFCHR", 0o020000),
          ("S_IFBLK", 0o060000),
          ("S_IFIFO", 0o010000),
          ("S_IFLNK", 0o120000),
          ("S_IFSOCK", 0o140000),
          ("O_CREAT", libc::O_CREAT),
          ("O_EXCL", libc::O_EXCL),
          ("O_TRUNC", libc::O_TRUNC),
          ("O_APPEND", libc::O_APPEND),
          ("S_IRWXU", 0o700),
          ("S_IRUSR", 0o400),
          ("S_IWUSR", 0o200),
          ("S_IXUSR", 0o100),
          ("S_IRWXG", 0o70),
          ("S_IRGRP", 0o40),
          ("S_IWGRP", 0o20),
          ("S_IXGRP", 0o10),
          ("S_IRWXO", 0o7),
          ("S_IROTH", 0o4),
          ("S_IWOTH", 0o2),
          ("S_IXOTH", 0o1),
          ("F_OK", 0),
          ("R_OK", 4),
          ("W_OK", 2),
          ("X_OK", 1),
          ("UV_FS_COPYFILE_EXCL", 1),
          ("COPYFILE_EXCL", 1),
          ("UV_FS_COPYFILE_FICLONE", 2),
          ("COPYFILE_FICLONE", 2),
          ("UV_FS_COPYFILE_FICLONE_FORCE", 4),
          ("COPYFILE_FICLONE_FORCE", 4),
        ];
        #[cfg(unix)]
        fs.extend([
          ("O_NOCTTY", libc::O_NOCTTY),
          ("O_DIRECTORY", libc::O_DIRECTORY),
          ("O_NOFOLLOW", libc::O_NOFOLLOW),
          ("O_SYNC", libc::O_SYNC),
          ("O_DSYNC", libc::O_DSYNC),
          ("O_NONBLOCK", libc::O_NONBLOCK),
          ("UV_FS_O_FILEMAP", 0),
          ("UV_FS_O_TEMPORARY", 0),
          ("UV_FS_O_SHORT_LIVED", 0),
          ("UV_FS_O_SEQUENTIAL", 0),
          ("UV_FS_O_RANDOM", 0),
        ]);
        #[cfg(target_vendor = "apple")]
        fs.push(("O_SYMLINK", libc::O_SYMLINK));
        let fs: serde_json::Map<_, _> = fs
          .into_iter()
          .map(|(name, value)| (name.to_owned(), json!(value)))
          .collect();
        Ok(json!({
            "fs":fs,
            "errno":errno,
            "signals":SIGNALS.iter().copied().collect::<HashMap<_, _>>(),
            "dlopen":dlopen,
        }))
      }
      "readFile" => {
        let data = if args[0].is_u64() {
          let mut data = Vec::new();
          (&*self.file(&args[0])?).read_to_end(&mut data)?;
          data
        } else if args[1]["flag"].is_null() || args[1]["flag"] == "r" {
          fs::read(path()?)?
        } else {
          let mut data = Vec::new();
          open_options(&args[1]["flag"], "r", &json!(0o666))?
            .open(path()?)?
            .read_to_end(&mut data)?;
          data
        };
        Ok(
          if args[1]["encoding"].as_str().is_some_and(|encoding| {
            encoding.eq_ignore_ascii_case("utf8") || encoding.eq_ignore_ascii_case("utf-8")
          }) {
            Value::String(
              String::from_utf8(data)
                .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned()),
            )
          } else {
            crate::engine::payload::write(data)
          },
        )
      }
      "writeFile" | "appendFile" => {
        if args[0].is_u64() {
          (&*self.file(&args[0])?).write_all(bytes(&args[1])?)?;
          return Ok(Value::Null);
        }
        open_options(
          &args[2]["flag"],
          if op == "appendFile" { "a" } else { "w" },
          &args[2]["mode"],
        )?
        .open(path()?)?
        .write_all(bytes(&args[1])?)?;
        Ok(Value::Null)
      }
      "mkdir" => {
        let path = path()?;
        let recursive = args[1]["recursive"] == true;
        let mut builder = fs::DirBuilder::new();
        builder.recursive(recursive);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(
          &mut builder,
          args[1]["mode"].as_u64().unwrap_or(0o777) as u32 & 0o7777,
        );
        if !recursive {
          builder.create(path)?;
          return Ok(Value::Null);
        }
        let first = path
          .ancestors()
          .take_while(|p| !p.as_os_str().is_empty() && fs::symlink_metadata(p).is_err())
          .last()
          .map(|p| p.to_string_lossy().into_owned());
        builder.create(&path)?;
        Ok(json!(first))
      }
      "glob.scan" => super::glob::scan(args),
      "glob.match" => super::glob::matches(args),
      "readdir" => {
        let root = path()?;
        let recursive = args[1]["recursive"] == true;
        let mut directories = vec![PathBuf::new()];
        let mut entries = Vec::new();
        let mut index = 0;
        while let Some(directory) = directories.get(index).cloned() {
          index += 1;
          let start = entries.len();
          for entry in fs::read_dir(root.join(&directory))? {
            let entry = entry?;
            let ty = entry.file_type()?;
            entries.push((directory.join(entry.file_name()), kind(ty)));
          }
          entries[start..].sort_unstable_by(|a, b| a.0.as_os_str().cmp(b.0.as_os_str()));
          if recursive {
            directories.extend(
              entries[start..]
                .iter()
                .filter(|(_, ty)| *ty == 0o040000)
                .map(|(name, _)| name.clone()),
            );
          }
        }
        // Names joined by NUL and one char per type: two strings reach JavaScript without JSON.
        let mut names = String::new();
        for (index, (name, _)) in entries.iter().enumerate() {
          if index > 0 {
            names.push('\0');
          }
          names.push_str(&name.to_string_lossy());
        }
        let types: String = entries
          .iter()
          .map(|&(_, ty)| char::from_u32(ty).unwrap_or('\0'))
          .collect();
        Ok(json!([names, types]))
      }
      "statfs" => {
        #[cfg(unix)]
        {
          let file = cpath()?;
          let mut info: libc::statfs = unsafe { std::mem::zeroed() };
          if unsafe { libc::statfs(file.as_ptr(), &mut info) } != 0 {
            return Err(std::io::Error::last_os_error().into());
          }
          #[cfg(target_os = "linux")]
          let fragment = info.f_frsize as u64;
          #[cfg(not(target_os = "linux"))]
          let fragment = info.f_bsize as u64;
          Ok(json!([
            info.f_type,
            info.f_bsize,
            fragment,
            info.f_blocks,
            info.f_bfree,
            info.f_bavail,
            info.f_files,
            info.f_ffree
          ]))
        }
        // As libuv, with the counts of the volume in its clusters. The byte counts of the `Ex` call don't overflow.
        #[cfg(windows)]
        {
          use std::os::windows::ffi::OsStrExt;
          use windows::{Win32::Storage::FileSystem::*, core::PCWSTR};
          let path = std::path::absolute(path()?)?;
          fs::metadata(&path)?;
          let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
          let mut root = vec![0u16; wide.len() + 1];
          let (mut sectors, mut size) = (0u32, 0u32);
          let (mut available, mut total, mut free) = (0u64, 0u64, 0u64);
          unsafe {
            GetVolumePathNameW(PCWSTR(wide.as_ptr()), &mut root)
              .and_then(|()| {
                GetDiskFreeSpaceW(
                  PCWSTR(root.as_ptr()),
                  Some(&mut sectors),
                  Some(&mut size),
                  None,
                  None,
                )
              })
              .and_then(|()| {
                GetDiskFreeSpaceExW(
                  PCWSTR(root.as_ptr()),
                  Some(&mut available),
                  Some(&mut total),
                  Some(&mut free),
                )
              })
              .map_err(std::io::Error::from)?;
          }
          let block = u64::from(sectors * size).max(1);
          Ok(json!([
            0,
            block,
            block,
            total / block,
            free / block,
            available / block,
            0,
            0
          ]))
        }
      }
      "stat" | "lstat" => {
        let path = path()?;
        // Windows gives file IDs only for a handle. FILE_FLAG_BACKUP_SEMANTICS opens folders, and
        // FILE_FLAG_OPEN_REPARSE_POINT the link itself.
        #[cfg(windows)]
        {
          use std::os::windows::fs::OpenOptionsExt;
          if let Ok(file) = OpenOptions::new()
            .access_mode(0)
            .custom_flags(0x0200_0000 | if op == "lstat" { 0x0020_0000 } else { 0 })
            .open(&path)
          {
            return Ok(stat(&file.metadata()?, Some(&file)));
          }
        }
        Ok(stat(
          &if op == "stat" {
            fs::metadata(path)?
          } else {
            fs::symlink_metadata(path)?
          },
          None,
        ))
      }
      "rename" => {
        fs::rename(path()?, args[1].as_str().context("Expected destination")?)?;
        Ok(Value::Null)
      }
      "copyFile" => {
        let (source, target) = (path()?, args[1].as_str().context("Expected destination")?);
        if args[2].as_u64().unwrap_or(0) & 1 != 0 && fs::symlink_metadata(target).is_ok() {
          return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists).into());
        }
        // Skip copies onto the same inode: fs::copy truncates the destination first.
        #[cfg(unix)]
        let same = {
          use std::os::unix::fs::MetadataExt;
          let source = fs::metadata(&source)?;
          fs::metadata(target)
            .is_ok_and(|target| target.dev() == source.dev() && target.ino() == source.ino())
        };
        #[cfg(not(unix))]
        let same = fs::canonicalize(target)
          .is_ok_and(|target| fs::canonicalize(&source).is_ok_and(|source| source == target));
        if !same {
          fs::copy(source, target)?;
        }
        Ok(Value::Null)
      }
      "link" => {
        fs::hard_link(path()?, args[1].as_str().context("Expected link")?)?;
        Ok(Value::Null)
      }
      "truncate" => {
        OpenOptions::new()
          .write(true)
          .open(path()?)?
          .set_len(args[1].as_u64().unwrap_or(0))?;
        Ok(Value::Null)
      }
      "utimes" | "lutimes" => {
        #[cfg(unix)]
        {
          let time = |value: &Value| -> Result<libc::timespec> {
            let seconds = value.as_f64().context("Expected time")?;
            Ok(libc::timespec {
              tv_sec: seconds.floor() as _,
              tv_nsec: ((seconds - seconds.floor()) * 1e9) as _,
            })
          };
          let times = [time(&args[1])?, time(&args[2])?];
          let file = cpath()?;
          let flags = if op == "lutimes" {
            libc::AT_SYMLINK_NOFOLLOW
          } else {
            0
          };
          if unsafe { libc::utimensat(libc::AT_FDCWD, file.as_ptr(), times.as_ptr(), flags) } != 0 {
            return Err(std::io::Error::last_os_error().into());
          }
        }
        #[cfg(windows)]
        {
          use std::os::windows::fs::OpenOptionsExt;
          // FILE_WRITE_ATTRIBUTES and FILE_FLAG_BACKUP_SEMANTICS permit timestamp changes on
          // directories and read-only files.
          OpenOptions::new()
            .access_mode(0x100)
            .custom_flags(0x0200_0000)
            .open(path()?)?
            .set_times(
              fs::FileTimes::new()
                .set_accessed(time(&args[1])?)
                .set_modified(time(&args[2])?),
            )?;
        }
        Ok(Value::Null)
      }
      "chown" | "lchown" => {
        #[cfg(unix)]
        {
          let file = cpath()?;
          let id = |value: &Value| value.as_i64().map_or(u32::MAX, |id| id as u32);
          let chown = if op == "lchown" {
            libc::lchown
          } else {
            libc::chown
          };
          if unsafe { chown(file.as_ptr(), id(&args[1]), id(&args[2])) } != 0 {
            return Err(std::io::Error::last_os_error().into());
          }
        }
        Ok(Value::Null)
      }
      "realpath" | "readlink" => {
        let path = if op == "realpath" {
          fs::canonicalize(path()?)?
        } else {
          fs::read_link(path()?)?
        };
        // Node.js gives Windows paths without the `\\?\` prefix.
        let path = path.to_string_lossy();
        Ok(json!(if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
          format!(r"\\{share}")
        } else if let Some(rest) = path.strip_prefix(r"\\?\")
          && rest.as_bytes().get(1) == Some(&b':')
        {
          rest.to_owned()
        } else {
          path.into_owned()
        }))
      }
      "symlink" => {
        let link = args[1].as_str().context("Expected link")?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(path()?, link)?;
        #[cfg(windows)]
        {
          use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle};
          // Windows links don't take `/`. A relative target is relative to the folder of the link, as in Node.js.
          let target = PathBuf::from(
            args[0]
              .as_str()
              .context("Expected path")?
              .replace('/', "\\"),
          );
          let link = PathBuf::from(link);
          let absolute = std::path::absolute(
            link
              .parent()
              .map_or(target.clone(), |dir| dir.join(&target)),
          )?;
          match args[2].as_str() {
            Some("junction") => {
              let wide: Vec<u16> = absolute.as_os_str().encode_wide().collect();
              let wide = wide.strip_prefix(&[92, 92, 63, 92][..]).unwrap_or(&wide);
              let substitute: Vec<u16> =
                r"\??\".encode_utf16().chain(wide.iter().copied()).collect();
              let (sub, print) = (substitute.len() * 2, wide.len() * 2);
              // REPARSE_DATA_BUFFER of a mount point: tag, size, reserved, then the offsets and sizes of both names.
              let mut data = Vec::with_capacity(20 + sub + print);
              data.extend(0xA000_0003u32.to_le_bytes());
              for value in [12 + sub + print, 0, 0, sub, sub + 2, print] {
                data.extend((value as u16).to_le_bytes());
              }
              for unit in substitute.iter().chain([&0]).chain(wide).chain([&0]) {
                data.extend(unit.to_le_bytes());
              }
              fs::create_dir(&link)?;
              let result = OpenOptions::new()
                .write(true)
                .custom_flags(0x0200_0000 | 0x0020_0000)
                .open(&link)
                .and_then(|folder| unsafe {
                  windows::Win32::System::IO::DeviceIoControl(
                    windows::Win32::Foundation::HANDLE(folder.as_raw_handle()),
                    windows::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT,
                    Some(data.as_ptr().cast()),
                    data.len() as u32,
                    None,
                    0,
                    None,
                    None,
                  )
                  .map_err(std::io::Error::from)
                });
              if let Err(error) = result {
                let _ = fs::remove_dir(&link);
                return Err(error.into());
              }
            }
            Some("dir") => std::os::windows::fs::symlink_dir(target, link)?,
            Some(_) => std::os::windows::fs::symlink_file(target, link)?,
            None if fs::metadata(&absolute).is_ok_and(|meta| meta.is_dir()) => {
              std::os::windows::fs::symlink_dir(target, link)?
            }
            None => std::os::windows::fs::symlink_file(target, link)?,
          }
        }
        Ok(Value::Null)
      }
      "chmod" => {
        let mode = args[1].as_u64().context("Expected mode")? as u32;
        #[cfg(unix)]
        {
          use std::os::unix::fs::PermissionsExt;
          fs::set_permissions(path()?, fs::Permissions::from_mode(mode))?;
        }
        // As libuv, Windows sets only the read-only flag, from the owner write bit.
        #[cfg(windows)]
        {
          let path = path()?;
          let mut permissions = fs::metadata(&path)?.permissions();
          permissions.set_readonly(mode & 0o200 == 0);
          fs::set_permissions(path, permissions)?;
        }
        Ok(Value::Null)
      }
      "exists" => {
        // Like Node, this asks access() rather than stat(), which costs a third more.
        #[cfg(unix)]
        {
          let path = cpath()?;
          Ok(Value::Bool(
            unsafe { libc::access(path.as_ptr(), libc::F_OK) } == 0,
          ))
        }
        #[cfg(not(unix))]
        Ok(Value::Bool(path()?.exists()))
      }
      "access" => {
        let mode = args[1].as_i64().unwrap_or(0) as i32;
        ensure!(mode & !7 == 0, "Invalid access mode");
        #[cfg(unix)]
        {
          let p = cpath()?;
          if unsafe { libc::access(p.as_ptr(), mode) } != 0 {
            return Err(std::io::Error::last_os_error().into());
          }
        }
        // As libuv: `W_OK` fails with EPERM (ERROR_ACCESS_DENIED) on a read-only file, not on a folder.
        #[cfg(windows)]
        {
          let meta = fs::metadata(path()?)?;
          if mode & 2 != 0 && meta.permissions().readonly() && !meta.is_dir() {
            return Err(std::io::Error::from_raw_os_error(5).into());
          }
        }
        Ok(Value::Null)
      }
      "unlink" => {
        let p = path()?;
        #[cfg(windows)]
        if dir_link(&fs::symlink_metadata(&p)?) {
          fs::remove_dir(p)?;
          return Ok(Value::Null);
        }
        fs::remove_file(p)?;
        Ok(Value::Null)
      }
      "rmdir" => {
        let p = path()?;
        if args[1]["recursive"] == true && fs::symlink_metadata(&p)?.is_dir() {
          fs::remove_dir_all(p)?;
        } else {
          fs::remove_dir(p)?;
        }
        Ok(Value::Null)
      }
      "rm" => {
        let p = path()?;
        let result = fs::symlink_metadata(&p).and_then(|meta| {
          #[cfg(windows)]
          if dir_link(&meta) {
            return fs::remove_dir(&p);
          }
          if !meta.is_dir() {
            fs::remove_file(&p)
          } else if args[1]["recursive"] == true {
            fs::remove_dir_all(&p)
          } else {
            Err(std::io::ErrorKind::IsADirectory.into())
          }
        });
        match result {
          Err(error)
            if !(args[1]["force"] == true && error.kind() == std::io::ErrorKind::NotFound) =>
          {
            Err(error.into())
          }
          _ => Ok(Value::Null),
        }
      }
      "mkdtemp" => {
        const CHARS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut folder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
        for _ in 0..100 {
          let mut random = [0u8; 6];
          getrandom::fill(&mut random)?;
          let p = format!(
            "{}{}",
            path()?.display(),
            random
              .iter()
              .map(|b| CHARS[*b as usize % CHARS.len()] as char)
              .collect::<String>()
          );
          match folder.create(&p) {
            Ok(()) => return Ok(json!(p)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
          }
        }
        bail!("Cannot create temporary directory")
      }
      "open" => {
        let file = Arc::new(open_options(&args[1], "r", &args[2])?.open(path()?)?);
        // Each context has its own table, so handles are unique in the process:
        // a handle from another context fails with EBADF, not with another file.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(FIRST_HANDLE);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.0.lock().unwrap().insert(id, file);
        Ok(json!(id))
      }
      "close" => {
        let id = args[0].as_u64().context("Expected descriptor")?;
        let removed = self.0.lock().unwrap().remove(&id).is_some();
        #[cfg(unix)]
        let closed = inherited(id) && unsafe { libc::close(id as libc::c_int) } == 0;
        #[cfg(not(unix))]
        let closed = false;
        if !removed && !closed {
          return Err(super::bad_file().into());
        }
        Ok(Value::Null)
      }
      "read" | "write" | "fsync" | "fdatasync" | "ftruncate" | "fstat" | "fchmod" | "fchown"
      | "futimes" => {
        let file = self.file(&args[0])?;
        match op {
          "read" => {
            let size = args[1].as_u64().context("Expected read size")? as usize;
            // The caller owns a buffer of this size already. A size that can't be had is an
            // error for the caller, and must not end the app.
            let mut data = Vec::new();
            data
              .try_reserve_exact(size)
              .map_err(|_| std::io::Error::from(std::io::ErrorKind::OutOfMemory))?;
            data.resize(size, 0);
            let count = read(&file, &mut data, args[2].as_u64())?;
            data.truncate(count);
            Ok(crate::engine::payload::write(data))
          }
          "write" => {
            let data = bytes(&args[1])?;
            Ok(json!(if let Some(position) = args[2].as_u64() {
              #[cfg(unix)]
              {
                use std::os::unix::fs::FileExt;
                file.write_at(data, position)?
              }
              #[cfg(windows)]
              {
                use std::os::windows::fs::FileExt;
                keep_position(&file, || file.seek_write(data, position))?
              }
            } else {
              (&*file).write(data)?
            }))
          }
          "fsync" => {
            file.sync_all()?;
            Ok(Value::Null)
          }
          "fdatasync" => {
            file.sync_data()?;
            Ok(Value::Null)
          }
          "fchmod" => {
            let mode = args[1].as_u64().context("Expected mode")? as u32;
            let mut permissions = file.metadata()?.permissions();
            #[cfg(unix)]
            {
              use std::os::unix::fs::PermissionsExt;
              permissions.set_mode(mode);
            }
            #[cfg(not(unix))]
            permissions.set_readonly(mode & 0o200 == 0);
            file.set_permissions(permissions)?;
            Ok(Value::Null)
          }
          "fchown" => {
            #[cfg(unix)]
            {
              use std::os::fd::AsRawFd;
              let id = |value: &Value| value.as_i64().map_or(u32::MAX, |id| id as u32);
              if unsafe { libc::fchown(file.as_raw_fd(), id(&args[1]), id(&args[2])) } != 0 {
                return Err(std::io::Error::last_os_error().into());
              }
            }
            Ok(Value::Null)
          }
          "futimes" => {
            file.set_times(
              fs::FileTimes::new()
                .set_accessed(time(&args[1])?)
                .set_modified(time(&args[2])?),
            )?;
            Ok(Value::Null)
          }
          "fstat" => Ok(stat(&file.metadata()?, Some(&file))),
          _ => {
            file.set_len(args[1].as_u64().context("Expected length")?)?;
            Ok(Value::Null)
          }
        }
      }
      _ => system::call(op, args),
    }
  }
}

// A junction or a symlink to a folder, which Windows removes as a folder. FILE_ATTRIBUTE_DIRECTORY and
// FILE_ATTRIBUTE_REPARSE_POINT.
#[cfg(windows)]
fn dir_link(meta: &fs::Metadata) -> bool {
  std::os::windows::fs::MetadataExt::file_attributes(meta) & 0x410 == 0x410
}

#[cfg(all(test, unix))]
mod tests {
  use std::os::fd::AsRawFd;

  #[test]
  fn scripts_reach_only_inherited_descriptors() {
    let files = super::Files::default();
    // Descriptors of the runtime have close-on-exec, so scripts can't use or close them.
    let own = tempfile::tempfile().unwrap();
    let fd = own.as_raw_fd();
    assert!(files.call("fstat", &serde_json::json!([fd])).is_err());
    assert!(files.call("close", &serde_json::json!([fd])).is_err());
    assert!(own.metadata().is_ok());
    // A descriptor without the flag is one that a child gets from its parent.
    let shared = unsafe { libc::fcntl(fd, libc::F_DUPFD, 64) };
    assert!(files.call("fstat", &serde_json::json!([shared])).is_ok());
    files.call("close", &serde_json::json!([shared])).unwrap();
    assert_eq!(unsafe { libc::fcntl(shared, libc::F_GETFD) }, -1);
  }

  #[test]
  fn temporary_folders_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let made = super::Files::default()
      .call("mkdtemp", &serde_json::json!([folder.path().join("a-")]))
      .unwrap();
    let mode = std::fs::metadata(made.as_str().unwrap())
      .unwrap()
      .permissions()
      .mode();
    // As in Node.js, whose mkdtemp(3) makes the folder for its owner only.
    assert_eq!(mode & 0o777, 0o700);
  }
}
