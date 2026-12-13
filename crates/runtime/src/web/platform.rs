use crate::node::system::Codec;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
  collections::HashMap,
  time::{Instant, SystemTime, UNIX_EPOCH},
};

// The most output of one `compression.write`. JavaScript calls again while a call returns this much.
const LIMIT: usize = 1 << 20;

pub struct State {
  origin: Instant,
  epoch: f64,
  next_id: u64,
  codecs: HashMap<u64, (Codec, bool)>,
}

impl Default for State {
  fn default() -> Self {
    Self {
      origin: Instant::now(),
      epoch: SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.,
      next_id: 0,
      codecs: HashMap::new(),
    }
  }
}

impl State {
  pub fn call(&mut self, op: &str, args: &Value) -> Result<Value> {
    match op {
      "time" => Ok(
        json!({"version": crate::VERSION, "chrome": crate::web::CHROME, "arch": if cfg!(target_arch = "aarch64") { "arm" } else { "x86" }, "platform": if cfg!(target_os = "macos") { "MacIntel".to_owned() } else if cfg!(target_os = "windows") { "Win32".to_owned() } else { format!("Linux {}", std::env::consts::ARCH) }, "origin": self.epoch, "now": self.origin.elapsed().as_secs_f64() * 1000.}),
      ),
      // As in Chrome: the macOS product version, or the Linux kernel version, with three parts. On Windows it is
      // the version of the API contract: Chrome reports 13 and later on Windows 11, and at most 10 before it.
      "version" => {
        #[cfg(target_os = "macos")]
        let text = {
          let mut buffer = [0u8; 64];
          let mut size = buffer.len();
          // SAFETY: the buffer and its size are valid, and sysctl writes at most `size` bytes.
          let ok = unsafe {
            libc::sysctlbyname(
              c"kern.osproductversion".as_ptr(),
              buffer.as_mut_ptr().cast(),
              &mut size,
              std::ptr::null_mut(),
              0,
            )
          } == 0;
          if ok {
            String::from_utf8_lossy(&buffer[..size])
              .trim_end_matches('\0')
              .to_owned()
          } else {
            String::new()
          }
        };
        #[cfg(target_os = "linux")]
        let text = {
          // SAFETY: `uname` fills the zeroed struct, and its fields end with a 0.
          let mut name: libc::utsname = unsafe { std::mem::zeroed() };
          if unsafe { libc::uname(&mut name) } == 0 {
            unsafe { std::ffi::CStr::from_ptr(name.release.as_ptr()) }
              .to_string_lossy()
              .into_owned()
          } else {
            String::new()
          }
        };
        #[cfg(windows)]
        let text = {
          use crate::node::system::win;
          // SAFETY: the struct has its size in the first field.
          let mut info: win::Version = unsafe { std::mem::zeroed() };
          info.size = size_of::<win::Version>() as u32;
          unsafe { win::RtlGetVersion(&mut info) };
          if info.build >= 22000 {
            "15.0.0"
          } else {
            "10.0.0"
          }
          .to_owned()
        };
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        let text = String::new();
        let parts: Vec<_> = text
          .split(|c: char| !c.is_ascii_digit())
          .take_while(|part| !part.is_empty())
          .take(3)
          .collect();
        Ok(json!(if parts.is_empty() {
          String::new()
        } else {
          (0..3)
            .map(|index| parts.get(index).copied().unwrap_or("0"))
            .collect::<Vec<_>>()
            .join(".")
        }))
      }
      "compression.new" => {
        let format = args[0].as_str().context("Expected compression format")?;
        ensure!(
          matches!(format, "gzip" | "deflate" | "deflate-raw")
            || format == "brotli" && args[1] == true,
          "Invalid compression format"
        );
        let mut codec = Codec::new(format, args[1] == true, None, None, None)?;
        // As in browsers, data after the end of a gzip stream is an error, not a next member.
        if let Codec::Decode(_, members, _) = &mut codec {
          *members = false;
        }
        self.next_id += 1;
        self.codecs.insert(self.next_id, (codec, false));
        Ok(json!(self.next_id))
      }
      // Reads all the input, or stops when the output has `LIMIT` bytes.
      "compression.write" => {
        let id = args[0].as_u64().context("Expected compression ID")?;
        let bytes = crate::node::bytes(&args[1])?;
        let finish = args[2] == true;
        let (codec, ended) = self
          .codecs
          .get_mut(&id)
          .context("Compression stream is closed")?;
        ensure!(!*ended || bytes.is_empty(), "Trailing compressed data");
        let (output, read) = codec.write(bytes, if finish { 4 } else { 0 }, ended, LIMIT)?;
        ensure!(!*ended || read == bytes.len(), "Trailing compressed data");
        ensure!(
          !finish || *ended || read > 0 || !output.is_empty(),
          "Incomplete compressed data"
        );
        Ok(json!({"read": read, "bytes": crate::jsc::payload::write(output), "done": *ended}))
      }
      "compression.close" => {
        self
          .codecs
          .remove(&args[0].as_u64().context("Expected compression ID")?);
        Ok(Value::Null)
      }
      _ => bail!("Unknown platform operation: {op}"),
    }
  }
}
