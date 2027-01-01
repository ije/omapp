use super::bytes;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

#[cfg(windows)]
pub(crate) mod win {
  #[repr(C)]
  pub struct Memory {
    pub length: u32,
    pub load: u32,
    pub total: u64,
    pub available: u64,
    pub page_total: u64,
    pub page_available: u64,
    pub virtual_total: u64,
    pub virtual_available: u64,
    pub extended: u64,
  }
  #[repr(C)]
  pub struct Counters {
    pub size: u32,
    pub faults: u32,
    pub peak: usize,
    pub working_set: usize,
    pub pools: [usize; 4],
    pub pagefile: usize,
    pub peak_pagefile: usize,
  }
  #[repr(C)]
  pub struct Version {
    pub size: u32,
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub platform: u32,
    pub service_pack: [u16; 128],
  }
  #[link(name = "kernel32")]
  unsafe extern "system" {
    pub fn GlobalMemoryStatusEx(memory: *mut Memory) -> i32;
    pub fn GetTickCount64() -> u64;
    pub fn GetCurrentProcess() -> isize;
    pub fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, size: u32) -> i32;
    pub fn GetProcessTimes(
      process: isize,
      creation: *mut u64,
      exit: *mut u64,
      kernel: *mut u64,
      user: *mut u64,
    ) -> i32;
    // The read, write and other operation counts, then their byte counts.
    pub fn GetProcessIoCounters(process: isize, counters: *mut [u64; 6]) -> i32;
    pub fn GetCurrentThread() -> isize;
    pub fn GetThreadTimes(
      thread: isize,
      creation: *mut u64,
      exit: *mut u64,
      kernel: *mut u64,
      user: *mut u64,
    ) -> i32;
  }
  // PROCESS_BASIC_INFORMATION.
  #[repr(C)]
  pub struct Basic {
    pub exit: i32,
    pub peb: usize,
    pub affinity: usize,
    pub priority: i32,
    pub id: usize,
    pub parent: usize,
  }
  #[link(name = "ntdll")]
  unsafe extern "system" {
    pub fn RtlGetVersion(version: *mut Version) -> i32;
    pub fn NtQueryInformationProcess(
      process: isize,
      class: u32,
      info: *mut Basic,
      size: u32,
      returned: *mut u32,
    ) -> i32;
  }
  pub fn memory() -> Memory {
    let mut memory: Memory = unsafe { std::mem::zeroed() };
    memory.length = size_of::<Memory>() as u32;
    unsafe { GlobalMemoryStatusEx(&mut memory) };
    memory
  }
}

#[cfg(target_os = "macos")]
fn sysctl<T: Copy>(name: &str) -> Option<T> {
  let name = std::ffi::CString::new(name).ok()?;
  let mut value: T = unsafe { std::mem::zeroed() };
  let mut size = size_of::<T>();
  (unsafe {
    libc::sysctlbyname(
      name.as_ptr(),
      (&raw mut value).cast(),
      &mut size,
      std::ptr::null_mut(),
      0,
    )
  } == 0)
    .then_some(value)
}

#[cfg(target_os = "linux")]
fn meminfo(key: &str) -> u64 {
  std::fs::read_to_string("/proc/meminfo")
    .ok()
    .and_then(|text| {
      text
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|value| value.trim().trim_end_matches(" kB").parse::<u64>().ok())
    })
    .map_or(0, |value| value * 1024)
}

#[derive(Clone)]
pub(crate) enum Hasher {
  Other(Box<dyn sha2::digest::DynDigest>),
  Digest(ring::digest::Context),
  Hmac(ring::hmac::Context),
  Keyed(Box<Hasher>, Box<Hasher>),
  Shake(Shake),
}

// SHAKE128 and SHAKE256: the Keccak sponge with the rate in bytes, the input that does not fill a block, and the
// output length.
#[derive(Clone)]
pub(crate) struct Shake {
  state: keccak::State1600,
  rate: usize,
  pending: Vec<u8>,
  length: usize,
}

impl Shake {
  fn new(rate: usize, length: usize) -> Self {
    Self {
      state: Default::default(),
      rate,
      pending: Vec::with_capacity(rate),
      length,
    }
  }
  fn absorb(state: &mut keccak::State1600, block: &[u8]) {
    for (lane, bytes) in state.iter_mut().zip(block.chunks(8)) {
      let mut word = [0; 8];
      word[..bytes.len()].copy_from_slice(bytes);
      *lane ^= u64::from_le_bytes(word);
    }
    keccak::Keccak::new().with_f1600(|f1600| f1600(state));
  }
  fn update(&mut self, mut data: &[u8]) {
    if !self.pending.is_empty() {
      let take = data.len().min(self.rate - self.pending.len());
      self.pending.extend_from_slice(&data[..take]);
      data = &data[take..];
      if self.pending.len() < self.rate {
        return;
      }
      Self::absorb(&mut self.state, &self.pending);
      self.pending.clear();
    }
    let blocks = data.chunks_exact(self.rate);
    self.pending.extend_from_slice(blocks.remainder());
    for block in blocks {
      Self::absorb(&mut self.state, block);
    }
  }
  fn finish(mut self) -> Vec<u8> {
    let mut block = std::mem::take(&mut self.pending);
    block.push(0x1f);
    block.resize(self.rate, 0);
    block[self.rate - 1] |= 0x80;
    Self::absorb(&mut self.state, &block);
    let mut out = Vec::with_capacity(self.length + self.rate);
    loop {
      out.extend(
        self.state[..self.rate / 8]
          .iter()
          .flat_map(|lane| lane.to_le_bytes()),
      );
      if out.len() >= self.length {
        out.truncate(self.length);
        return out;
      }
      keccak::Keccak::new().with_f1600(|f1600| f1600(&mut self.state));
    }
  }
}

impl Hasher {
  pub(crate) fn new(name: &str, key: Option<&[u8]>) -> Result<Self> {
    use sha2::Digest;
    if let Some(key) = key {
      ensure!(
        !name.starts_with("shake"),
        "Digest method not supported: {name}"
      );
      let algorithm = match name {
        "sha1" => ring::hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
        "sha256" => ring::hmac::HMAC_SHA256,
        "sha384" => ring::hmac::HMAC_SHA384,
        "sha512" => ring::hmac::HMAC_SHA512,
        _ => {
          let size = match name {
            "sha512-256" => 128,
            "sha3-224" => 144,
            "sha3-256" => 136,
            "sha3-384" => 104,
            "sha3-512" => 72,
            _ => 64,
          };
          let mut block = key.to_vec();
          if block.len() > size {
            let mut hasher = Self::new(name, None)?;
            hasher.update(&block);
            block = hasher.digest();
          }
          block.resize(size, 0);
          let mut pads = [Self::new(name, None)?, Self::new(name, None)?];
          for (hasher, pad) in pads.iter_mut().zip([0x36, 0x5c]) {
            hasher.update(&block.iter().map(|byte| byte ^ pad).collect::<Vec<_>>());
          }
          let [inner, outer] = pads;
          return Ok(Self::Keyed(Box::new(inner), Box::new(outer)));
        }
      };
      return Ok(Self::Hmac(ring::hmac::Context::with_key(
        &ring::hmac::Key::new(algorithm, key),
      )));
    }
    let algorithm = match name {
      "md5" => return Ok(Self::Other(Box::new(md5::Md5::new()))),
      "sha224" => return Ok(Self::Other(Box::new(sha2::Sha224::new()))),
      "sha3-224" => return Ok(Self::Other(Box::new(sha3::Sha3_224::new()))),
      "sha3-256" => return Ok(Self::Other(Box::new(sha3::Sha3_256::new()))),
      "sha3-384" => return Ok(Self::Other(Box::new(sha3::Sha3_384::new()))),
      "sha3-512" => return Ok(Self::Other(Box::new(sha3::Sha3_512::new()))),
      "ripemd160" => return Ok(Self::Other(Box::new(ripemd::Ripemd160::new()))),
      "shake128" => return Ok(Self::Shake(Shake::new(168, 16))),
      "shake256" => return Ok(Self::Shake(Shake::new(136, 32))),
      "sha1" => &ring::digest::SHA1_FOR_LEGACY_USE_ONLY,
      "sha256" => &ring::digest::SHA256,
      "sha384" => &ring::digest::SHA384,
      "sha512" => &ring::digest::SHA512,
      "sha512-256" => &ring::digest::SHA512_256,
      name => bail!("Digest method not supported: {name}"),
    };
    Ok(Self::Digest(ring::digest::Context::new(algorithm)))
  }
  pub(crate) fn update(&mut self, data: &[u8]) {
    match self {
      Self::Other(hasher) => hasher.update(data),
      Self::Digest(context) => context.update(data),
      Self::Hmac(context) => context.update(data),
      Self::Keyed(inner, _) => inner.update(data),
      Self::Shake(shake) => shake.update(data),
    }
  }
  // Sets the output length of SHAKE.
  pub(crate) fn length(mut self, length: usize) -> Self {
    if let Self::Shake(shake) = &mut self {
      shake.length = length;
    }
    self
  }
  pub(crate) fn digest(self) -> Vec<u8> {
    match self {
      Self::Other(hasher) => hasher.finalize().into_vec(),
      Self::Digest(context) => context.finish().as_ref().to_vec(),
      Self::Hmac(context) => context.sign().as_ref().to_vec(),
      Self::Keyed(inner, mut outer) => {
        outer.update(&inner.digest());
        outer.digest()
      }
      Self::Shake(shake) => shake.finish(),
    }
  }
}

pub(crate) enum Codec {
  Encode(flate2::Compress),
  // Whether a gzip member that ends goes on to the next one, and the dictionary of a zlib stream, which waits here
  // until its header asks for it.
  Decode(flate2::Decompress, bool, Option<Vec<u8>>),
  Brotli(Brotli),
  Zstd(Box<Zstd>),
  ZstdEncode(zstd_safe::CCtx<'static>),
}

// A Zstd decoder that takes input in any pieces and buffers unread data between writes.
pub(crate) struct Zstd {
  decoder: ruzstd::decoding::FrameDecoder,
  input: Vec<u8>,
  // Index of the first unread byte.
  start: usize,
  // The largest window, as `ZSTD_d_windowLogMax`.
  window: u64,
  // In a frame: whether it has a checksum, and whether its last block is decoded.
  frame: Option<(bool, bool)>,
  skip: u64,
  // A frame ended, so input that starts no frame is junk after the end, not an error.
  frames: bool,
}

impl Zstd {
  fn new(window_log: u64, dictionary: Option<&[u8]>) -> Self {
    let mut decoder = ruzstd::decoding::FrameDecoder::new();
    // Only dictionaries in the Zstd format have an ID that a frame can ask for.
    if let Some(dictionary) =
      dictionary.and_then(|raw| ruzstd::decoding::Dictionary::decode_dict(raw).ok())
    {
      decoder.add_dict(dictionary).ok();
    }
    Self {
      decoder,
      input: Vec::new(),
      start: 0,
      window: 1 << window_log.clamp(10, 31),
      frame: None,
      skip: 0,
      frames: false,
    }
  }

  // Output grows up to `limit` bytes. Returns the output and how much input it read.
  // `end` is set for ZSTD_e_end.
  fn write(
    &mut self,
    input: &[u8],
    end: bool,
    ended: &mut bool,
    limit: usize,
  ) -> Result<(Vec<u8>, usize)> {
    use ruzstd::decoding::errors::FrameDecoderError;
    let corrupt = |error: FrameDecoderError| match error {
      FrameDecoderError::DictNotProvided { .. } => anyhow::anyhow!("Dictionary mismatch"),
      FrameDecoderError::WindowSizeTooBig { .. } => {
        anyhow::anyhow!("Frame requires too much memory for decoding")
      }
      _ => anyhow::anyhow!("Data corruption detected"),
    };
    self.input.extend_from_slice(input);
    let (mut output, mut size, mut at) = (Vec::new(), 0, self.start);
    let junk = loop {
      let rest = &self.input[at..];
      if self.skip > 0 {
        let length = rest.len().min(self.skip as usize);
        (at, self.skip) = (at + length, self.skip - length as u64);
        if self.skip > 0 {
          break None;
        }
        continue;
      }
      let Some((checksum, last)) = self.frame else {
        let Some(&first) = rest.first() else {
          break None;
        };
        let head = &rest[..rest.len().min(4)];
        let skippable = first & 0xf0 == 0x50 && head[1..] == [0x2a, 0x4d, 0x18][..head.len() - 1];
        if !skippable && head != &[0x28, 0xb5, 0x2f, 0xfd][..head.len()] {
          ensure!(self.frames, "Unknown frame descriptor");
          break Some(at);
        }
        // At the end, a part of a frame identifier after a frame is junk.
        if end && self.frames && rest.len() < 4 {
          break Some(at);
        }
        if skippable {
          if rest.len() < 8 {
            break None;
          }
          self.skip = u64::from(u32::from_le_bytes(rest[4..8].try_into()?));
          at += 8;
          continue;
        }
        let Some(&descriptor) = rest.get(4) else {
          break None;
        };
        let single = descriptor & 0x20 != 0;
        let sizes = [usize::from(single), 2, 4, 8][usize::from(descriptor >> 6)];
        let length = 5 + usize::from(!single) + [0, 1, 2, 4][usize::from(descriptor & 3)] + sizes;
        if rest.len() < length {
          break None;
        }
        let window = if single {
          let mut bytes = [0; 8];
          bytes[..sizes].copy_from_slice(&rest[length - sizes..length]);
          u64::from_le_bytes(bytes) + if sizes == 2 { 256 } else { 0 }
        } else {
          let base = 1u64 << (10 + (rest[5] >> 3));
          base + base / 8 * u64::from(rest[5] & 7)
        };
        ensure!(
          window <= self.window,
          "Frame requires too much memory for decoding"
        );
        self.decoder.init(&rest[..length]).map_err(corrupt)?;
        self.frame = Some((descriptor & 4 != 0, false));
        at += length;
        continue;
      };
      // Warning: with less than 4 bytes, the decoder takes a checksum that it did not read.
      if last && checksum && self.decoder.get_checksum_from_data().is_none() {
        if rest.len() < 4 {
          break None;
        }
        self
          .decoder
          .decode_from_to(&rest[..4], &mut [])
          .map_err(corrupt)?;
        at += 4;
      }
      while self.decoder.can_collect() > 0 && size < limit {
        if size == output.len() {
          output.resize(size + size.max(64 << 10).min(limit - size), 0);
        }
        size += self
          .decoder
          .decode_from_to(&[], &mut output[size..])
          .map_err(corrupt)?
          .1;
      }
      if last {
        if self.decoder.can_collect() > 0 {
          break None;
        }
        ensure!(
          self.decoder.get_checksum_from_data()
            == self.decoder.get_calculated_checksum().filter(|_| checksum),
          "Restored data doesn't match checksum"
        );
        (self.frame, self.frames) = (None, true);
        continue;
      }
      // Gives the decoder one whole block, so it never reads a part of one.
      if size == limit || rest.len() < 3 {
        break None;
      }
      let header = u32::from(rest[0]) | u32::from(rest[1]) << 8 | u32::from(rest[2]) << 16;
      let kind = header >> 1 & 3;
      ensure!(
        kind != 3 && header >> 3 <= 128 << 10,
        "Data corruption detected"
      );
      let length = 3 + if kind == 1 { 1 } else { header as usize >> 3 };
      if rest.len() < length {
        break None;
      }
      self
        .decoder
        .decode_from_to(&rest[..length], &mut [])
        .map_err(corrupt)?;
      self.frame = Some((checksum, header & 1 != 0));
      at += length;
    };
    output.truncate(size);
    let read = match junk {
      Some(at) => {
        let junk = self.input.len() - at;
        self.input.clear();
        self.start = 0;
        input.len().saturating_sub(junk)
      }
      None => {
        // Compact only when we have consumed at least as many bytes as we need to move.
        self.start = if at >= self.input.len() - at {
          self.input.drain(..at);
          0
        } else {
          at
        };
        input.len()
      }
    };
    *ended = junk.is_some()
      || self.frames && self.frame.is_none() && self.skip == 0 && self.input.is_empty();
    Ok((output, read))
  }
}

// macOS decodes Brotli in libcompression, so the runtime ships no decoder there.
#[cfg(target_os = "macos")]
pub(crate) struct Brotli(Box<[usize; 5]>);

#[cfg(target_os = "macos")]
#[link(name = "compression")]
unsafe extern "C" {
  fn compression_stream_init(stream: *mut [usize; 5], operation: i32, algorithm: i32) -> i32;
  fn compression_stream_process(stream: *mut [usize; 5], flags: i32) -> i32;
  fn compression_stream_destroy(stream: *mut [usize; 5]) -> i32;
}

#[cfg(target_os = "macos")]
unsafe impl Send for Brotli {}

#[cfg(target_os = "macos")]
impl Drop for Brotli {
  fn drop(&mut self) {
    unsafe { compression_stream_destroy(&mut *self.0) };
  }
}

#[cfg(target_os = "macos")]
impl Brotli {
  // libcompression takes no quality or window size, and it can't flush before the end.
  pub(crate) fn new(encode: bool, _quality: Option<i64>, _window: Option<u64>) -> Result<Self> {
    let mut stream = Box::new([0; 5]);
    ensure!(
      unsafe { compression_stream_init(&mut *stream, i32::from(!encode), 0xB02) } == 0,
      "Brotli is not available"
    );
    Ok(Self(stream))
  }

  // The fields are dst_ptr, dst_size, src_ptr, src_size and state. Output grows up to `limit` bytes.
  // Returns whether the stream ended and how much input it read.
  pub(crate) fn process(
    &mut self,
    input: &[u8],
    flush: u64,
    output: &mut Vec<u8>,
    limit: usize,
  ) -> Result<(bool, usize)> {
    let stream = &mut *self.0;
    (stream[2], stream[3]) = (input.as_ptr() as usize, input.len());
    loop {
      let size = output.len();
      if size == output.capacity() {
        output.reserve((size.max(input.len() / 2 + 1024)).min(limit - size));
      }
      let free = (output.capacity() - size).min(limit - size);
      (stream[0], stream[1]) = (output.as_mut_ptr() as usize + size, free);
      let status = unsafe { compression_stream_process(stream, i32::from(matches!(flush, 2 | 4))) };
      unsafe { output.set_len(size + free - stream[1]) };
      let read = input.len() - stream[3];
      match status {
        1 => return Ok((true, read)),
        0 if output.len() == limit || stream[3] == 0 && stream[1] > 0 => return Ok((false, read)),
        0 => {}
        _ => bail!("Decompression failed"),
      }
    }
  }
}

#[cfg(not(target_os = "macos"))]
pub(crate) struct Brotli(Box<brotli_decompressor::BrotliState<HeapAlloc, HeapAlloc, HeapAlloc>>);

#[cfg(not(target_os = "macos"))]
#[derive(Default)]
pub(crate) struct Cell<T>(Box<[T]>);

#[cfg(not(target_os = "macos"))]
impl<T> brotli_decompressor::SliceWrapper<T> for Cell<T> {
  fn slice(&self) -> &[T] {
    &self.0
  }
}

#[cfg(not(target_os = "macos"))]
impl<T> brotli_decompressor::SliceWrapperMut<T> for Cell<T> {
  fn slice_mut(&mut self) -> &mut [T] {
    &mut self.0
  }
}

#[cfg(not(target_os = "macos"))]
pub(crate) struct HeapAlloc;

#[cfg(not(target_os = "macos"))]
impl<T: Clone + Default> brotli_decompressor::Allocator<T> for HeapAlloc {
  type AllocatedMemory = Cell<T>;
  fn alloc_cell(&mut self, len: usize) -> Cell<T> {
    Cell(vec![T::default(); len].into_boxed_slice())
  }
  fn free_cell(&mut self, _data: Cell<T>) {}
}

#[cfg(not(target_os = "macos"))]
impl Brotli {
  // A pure Rust encoder costs about 840 KB in the runtime, so only macOS, which has one in the OS, compresses.
  pub(crate) fn new(encode: bool, _quality: Option<i64>, _window: Option<u64>) -> Result<Self> {
    ensure!(!encode, "Brotli compression is only available on macOS");
    Ok(Self(Box::new(brotli_decompressor::BrotliState::new(
      HeapAlloc, HeapAlloc, HeapAlloc,
    ))))
  }

  // Output grows up to `limit` bytes. Returns whether the stream ended and how much input it read.
  pub(crate) fn process(
    &mut self,
    input: &[u8],
    _flush: u64,
    output: &mut Vec<u8>,
    limit: usize,
  ) -> Result<(bool, usize)> {
    use brotli_decompressor::BrotliResult;
    let (mut available_in, mut read) = (input.len(), 0);
    loop {
      let start = output.len();
      let grow = start.max(input.len() / 2 + 1024).min(limit - start);
      output.resize(start + grow, 0);
      let (mut available_out, mut written, mut total) = (grow, start, 0);
      let result = brotli_decompressor::BrotliDecompressStream(
        &mut available_in,
        &mut read,
        input,
        &mut available_out,
        &mut written,
        output,
        &mut total,
        &mut self.0,
      );
      output.truncate(written);
      match result {
        BrotliResult::ResultSuccess => return Ok((true, read)),
        BrotliResult::NeedsMoreInput => return Ok((false, read)),
        BrotliResult::NeedsMoreOutput if output.len() == limit => return Ok((false, read)),
        BrotliResult::NeedsMoreOutput => {}
        BrotliResult::ResultFailure => bail!("Decompression failed"),
      }
    }
  }
}

impl Codec {
  pub(crate) fn new(
    format: &str,
    inflate: bool,
    options: Option<&Value>,
    bits: Option<u64>,
    dictionary: Option<&[u8]>,
  ) -> Result<Self> {
    use flate2::{Compress, Compression, Decompress};
    let level = options.and_then(Value::as_i64);
    let (quality, window) = (level, bits);
    let level = match level {
      Some(level @ 0..=9) => Compression::new(level as u32),
      _ => Compression::default(),
    };
    let bits = bits.filter(|bits| (9..=15).contains(bits)).unwrap_or(15) as u8;
    let mut codec = match (format, inflate) {
      ("gzip", false) => Self::Encode(Compress::new_gzip(level, bits)),
      ("deflate" | "deflate-raw", false) => Self::Encode(Compress::new_with_window_bits(
        level,
        format == "deflate",
        bits,
      )),
      ("gzip", true) => Self::Decode(Decompress::new_gzip(bits), true, None),
      ("brotli", _) => Self::Brotli(Brotli::new(!inflate, quality, window)?),
      ("zstd", true) => Self::Zstd(Box::new(Zstd::new(window.unwrap_or(27), dictionary))),
      ("zstd", false) => {
        use zstd_safe::CParameter::*;
        let mut encoder = zstd_safe::CCtx::create();
        for (id, value) in options.and_then(Value::as_object).into_iter().flatten() {
          let number = value.as_i64().context("Invalid Zstd parameter")?;
          let n = number as u32;
          let param = match id.as_str() {
            "100" => CompressionLevel(number as i32),
            "101" => WindowLog(n),
            "102" => HashLog(n),
            "103" => ChainLog(n),
            "104" => SearchLog(n),
            "105" => MinMatch(n),
            "106" => TargetLength(n),
            "107" if n == 0 => continue,
            "107" => {
              use zstd_safe::Strategy::*;
              let strategies = [
                ZSTD_fast,
                ZSTD_dfast,
                ZSTD_greedy,
                ZSTD_lazy,
                ZSTD_lazy2,
                ZSTD_btlazy2,
                ZSTD_btopt,
                ZSTD_btultra,
                ZSTD_btultra2,
              ];
              Strategy(
                *strategies
                  .get(n as usize - 1)
                  .context("Setting parameter failed")?,
              )
            }
            "160" => EnableLongDistanceMatching(n != 0),
            "161" => LdmHashLog(n),
            "162" => LdmMinMatch(n),
            "163" => LdmBucketSizeLog(n),
            "164" => LdmHashRateLog(n),
            "200" => ContentSizeFlag(n != 0),
            "201" => ChecksumFlag(n != 0),
            "202" => DictIdFlag(n != 0),
            "400" => NbWorkers(n),
            "401" => JobSize(n),
            "402" => OverlapSizeLog(n),
            _ => bail!("Setting parameter failed"),
          };
          encoder
            .set_parameter(param)
            .map_err(|err| anyhow::anyhow!(zstd_safe::get_error_name(err)))?;
        }
        Self::ZstdEncode(encoder)
      }
      ("deflate" | "deflate-raw", true) => Self::Decode(
        Decompress::new_with_window_bits(format == "deflate", bits),
        false,
        None,
      ),
      _ => bail!("Unsupported zlib format"),
    };
    if let Some(dictionary) = dictionary {
      match &mut codec {
        Self::Encode(encoder) => encoder.set_dictionary(dictionary).map(drop)?,
        Self::Decode(_, _, pending) if format == "deflate" => *pending = Some(dictionary.to_vec()),
        Self::Decode(decoder, ..) => decoder.set_dictionary(dictionary).map(drop)?,
        Self::ZstdEncode(encoder) => {
          encoder
            .load_dictionary(dictionary)
            .map_err(|err| anyhow::anyhow!(zstd_safe::get_error_name(err)))?;
        }
        Self::Brotli(_) | Self::Zstd(_) => {}
      }
    }
    Ok(codec)
  }

  // Stops when the output has `limit` bytes, and returns the output and the count of input bytes it read.
  pub(crate) fn write(
    &mut self,
    mut input: &[u8],
    flush: u64,
    ended: &mut bool,
    limit: usize,
  ) -> Result<(Vec<u8>, usize)> {
    use flate2::{Decompress, FlushCompress, FlushDecompress, Status};
    if let Self::Brotli(brotli) = self {
      let mut output = Vec::new();
      if *ended {
        return Ok((output, 0));
      }
      let read;
      (*ended, read) = brotli.process(input, flush, &mut output, limit)?;
      return Ok((output, read));
    }
    if let Self::Zstd(zstd) = self {
      return zstd.write(input, flush == 2, ended, limit);
    }
    let length = input.len();
    let (mut output, mut size) = (Vec::new(), 0);
    loop {
      if size == output.len() {
        let grow = size.max(input.len() / 2 + 1024).min(limit - size);
        output.resize(size + grow, 0);
      }
      let (status, read, written) = match self {
        Self::ZstdEncode(encoder) => {
          use zstd_safe::{InBuffer, OutBuffer, zstd_sys::ZSTD_EndDirective::*};
          if *ended {
            break;
          }
          let mut src = InBuffer::around(input);
          let mut dst = OutBuffer::around(&mut output[size..]);
          let op = match flush {
            2 => ZSTD_e_end,
            1 => ZSTD_e_flush,
            _ => ZSTD_e_continue,
          };
          let pending = encoder
            .compress_stream2(&mut dst, &mut src, op)
            .map_err(|err| anyhow::anyhow!(zstd_safe::get_error_name(err)))?;
          input = &input[src.pos()..];
          size += dst.pos();
          *ended = flush == 2 && pending == 0;
          if size == limit || input.is_empty() && (flush == 0 || pending == 0) {
            break;
          }
          continue;
        }
        Self::Brotli(_) | Self::Zstd(_) => break,
        Self::Encode(encoder) => {
          if *ended {
            break;
          }
          let (read, written) = (encoder.total_in(), encoder.total_out());
          let mode = match flush {
            4 => FlushCompress::Finish,
            3 => FlushCompress::Full,
            1 | 2 => FlushCompress::Sync,
            _ => FlushCompress::None,
          };
          let status = encoder
            .compress(input, &mut output[size..], mode)
            .map_err(|error| {
              anyhow::anyhow!("{}", error.message().unwrap_or("compression failed"))
            })?;
          (
            status,
            encoder.total_in() - read,
            encoder.total_out() - written,
          )
        }
        Self::Decode(decoder, gzip, dictionary) => {
          // As in Node.js, a byte other than zero after a gzip member starts the next member.
          if *ended && *gzip && input.first().is_some_and(|byte| *byte != 0) {
            *decoder = Decompress::new_gzip(15);
            *ended = false;
          }
          if *ended {
            break;
          }
          let (read, written) = (decoder.total_in(), decoder.total_out());
          let mode = if flush == 4 {
            FlushDecompress::Finish
          } else {
            FlushDecompress::Sync
          };
          let mut result = decoder.decompress(input, &mut output[size..], mode);
          if result
            .as_ref()
            .is_err_and(|error| error.needs_dictionary().is_some())
          {
            let dictionary = dictionary.take().context("Missing dictionary")?;
            decoder
              .set_dictionary(&dictionary)
              .ok()
              .context("Bad dictionary")?;
            let rest = &input[(decoder.total_in() - read) as usize..];
            let at = size + (decoder.total_out() - written) as usize;
            result = decoder.decompress(rest, &mut output[at..], mode);
          }
          let status = result
            .map_err(|error| anyhow::anyhow!("{}", error.message().unwrap_or("invalid data")))?;
          (
            status,
            decoder.total_in() - read,
            decoder.total_out() - written,
          )
        }
      };
      size += written as usize;
      input = &input[read as usize..];
      *ended |= status == Status::StreamEnd;
      if *ended && input.is_empty()
        || !*ended && input.is_empty() && size < output.len()
        || read == 0 && written == 0 && !*ended
        || size == limit
      {
        break;
      }
    }
    output.truncate(size);
    Ok((output, length - input.len()))
  }
}

pub(crate) fn call(op: &str, args: &Value) -> Result<Value> {
  match op {
    "keygen" => crate::web::crypto::call("generate", args),
    "prime" => crate::web::crypto::call("prime", args),
    "hkdf" => {
      let name = args[0].as_str().context("Expected digest")?;
      let length = args[4].as_u64().context("Expected key length")? as usize;
      ensure!(length <= 255 * 64, "Invalid key length");
      let mut extract = Hasher::new(name, Some(bytes(&args[2])?))?;
      extract.update(bytes(&args[1])?);
      let key = extract.digest();
      let info = bytes(&args[3])?;
      let (mut output, mut block) = (Vec::with_capacity(length + 64), Vec::new());
      for counter in 1..=255u8 {
        if output.len() >= length {
          break;
        }
        let mut mac = Hasher::new(name, Some(&key))?;
        mac.update(&block);
        mac.update(info);
        mac.update(&[counter]);
        block = mac.digest();
        output.extend_from_slice(&block);
      }
      ensure!(output.len() >= length, "Invalid key length");
      output.truncate(length);
      Ok(crate::engine::payload::write(output))
    }
    "scrypt" => {
      let [n, r, p, length, limit] = [2, 3, 4, 5, 6].map(|index| args[index].as_u64().unwrap_or(0));
      ensure!(
        n > 1
          && n.is_power_of_two()
          && r > 0
          && p > 0
          && r.checked_mul(p).is_some_and(|size| size < 1 << 30)
          && length <= 1 << 26,
        "Invalid scrypt params"
      );
      ensure!(
        128u64
          .saturating_mul(r)
          .saturating_mul(n.saturating_add(2 + p))
          <= limit,
        "Invalid scrypt params: memory limit exceeded"
      );
      let (n, r) = (n as usize, r as usize);
      let password = bytes(&args[0])?;
      let once = std::num::NonZeroU32::MIN;
      let mut blocks = vec![0u8; 128 * r * p as usize];
      ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA256,
        once,
        bytes(&args[1])?,
        password,
        &mut blocks,
      );
      let (mut v, mut x, mut y) = (
        vec![0u32; 32 * r * n],
        vec![0u32; 32 * r],
        vec![0u32; 32 * r],
      );
      let mix = |x: &mut [u32], y: &mut [u32]| {
        let mut t: [u32; 16] = x[x.len() - 16..].try_into().unwrap();
        for i in 0..2 * r {
          t.iter_mut().zip(&x[i * 16..]).for_each(|(a, b)| *a ^= b);
          let mut s = t;
          for _ in 0..4 {
            for [a, b, c, d] in [
              [0, 4, 8, 12],
              [5, 9, 13, 1],
              [10, 14, 2, 6],
              [15, 3, 7, 11],
              [0, 1, 2, 3],
              [5, 6, 7, 4],
              [10, 11, 8, 9],
              [15, 12, 13, 14],
            ] {
              s[b] ^= s[a].wrapping_add(s[d]).rotate_left(7);
              s[c] ^= s[b].wrapping_add(s[a]).rotate_left(9);
              s[d] ^= s[c].wrapping_add(s[b]).rotate_left(13);
              s[a] ^= s[d].wrapping_add(s[c]).rotate_left(18);
            }
          }
          t.iter_mut()
            .zip(s)
            .for_each(|(a, b)| *a = a.wrapping_add(b));
          let at = (i / 2 + i % 2 * r) * 16;
          y[at..at + 16].copy_from_slice(&t);
        }
        x.copy_from_slice(y);
      };
      for block in blocks.chunks_exact_mut(128 * r) {
        for (word, chunk) in x.iter_mut().zip(block.as_chunks::<4>().0) {
          *word = u32::from_le_bytes(*chunk);
        }
        for chunk in v.chunks_exact_mut(32 * r) {
          chunk.copy_from_slice(&x);
          mix(&mut x, &mut y);
        }
        for _ in 0..n {
          let j = x[32 * r - 16] as usize & (n - 1);
          x.iter_mut()
            .zip(&v[j * 32 * r..])
            .for_each(|(a, b)| *a ^= b);
          mix(&mut x, &mut y);
        }
        for (chunk, word) in block.as_chunks_mut::<4>().0.iter_mut().zip(&x) {
          *chunk = word.to_le_bytes();
        }
      }
      let mut key = vec![0; length as usize];
      ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA256,
        once,
        &blocks,
        password,
        &mut key,
      );
      Ok(crate::engine::payload::write(key))
    }
    "pbkdf2" => {
      let algorithm = match args[4].as_str().unwrap_or("") {
        "sha1" => Some(ring::pbkdf2::PBKDF2_HMAC_SHA1),
        "sha256" => Some(ring::pbkdf2::PBKDF2_HMAC_SHA256),
        "sha384" => Some(ring::pbkdf2::PBKDF2_HMAC_SHA384),
        "sha512" => Some(ring::pbkdf2::PBKDF2_HMAC_SHA512),
        _ => None,
      };
      let iterations = u32::try_from(args[2].as_u64().context("Expected iterations")?)
        .ok()
        .and_then(std::num::NonZeroU32::new)
        .context("Iterations must be a positive 32-bit integer")?;
      let length = args[3].as_u64().context("Expected key length")?;
      ensure!(length <= 1 << 26, "Key length exceeds 64 MiB");
      let mut key = vec![0; length as usize];
      if let Some(algorithm) = algorithm
        && length > 0
      {
        ring::pbkdf2::derive(
          algorithm,
          iterations,
          bytes(&args[1])?,
          bytes(&args[0])?,
          &mut key,
        );
      } else if length > 0 {
        let mac = Hasher::new(args[4].as_str().unwrap_or(""), Some(bytes(&args[0])?))?;
        let salt = bytes(&args[1])?;
        let size = mac.clone().digest().len();
        for (index, block) in key.chunks_mut(size).enumerate() {
          let mut next = mac.clone();
          next.update(salt);
          next.update(&(index as u32 + 1).to_be_bytes());
          let mut round = next.digest();
          let mut sum = round.clone();
          for _ in 1..iterations.get() {
            let mut next = mac.clone();
            next.update(&round);
            round = next.digest();
            sum.iter_mut().zip(&round).for_each(|(a, b)| *a ^= b);
          }
          block.copy_from_slice(&sum[..block.len()]);
        }
      }
      Ok(crate::engine::payload::write(key))
    }
    "zlib" => {
      let input = bytes(&args[2])?;
      let format = match args[0].as_str().unwrap_or("") {
        "unzip" if input.starts_with(&[0x1f, 0x8b]) => "gzip",
        "unzip" => "deflate",
        format => format,
      };
      let (inflate, reject) = (args[1] == true, args[8] == true);
      let dictionary = (!args[6].is_null()).then(|| bytes(&args[6])).transpose()?;
      let mut ended = false;
      let limit = args[4].as_u64().unwrap_or(1 << 30).min(1 << 32) as usize;
      let flush = args[7].as_u64().unwrap_or(4);
      let mut codec = Codec::new(format, inflate, args.get(3), args[5].as_u64(), dictionary)?;
      if let Codec::Decode(_, members, _) = &mut codec {
        *members &= !reject;
      }
      let (output, read) = codec.write(input, flush, &mut ended, limit + 1)?;
      ensure!(
        output.len() <= limit,
        "Cannot create a Buffer larger than {limit} bytes"
      );
      ensure!(
        !reject || !ended || read == input.len(),
        "Trailing junk found after the end of the compressed stream"
      );
      // Brotli and Zstd finish with 2, the other formats with 4.
      ensure!(
        !inflate
          || ended
          || flush
            != if matches!(format, "brotli" | "zstd") {
              2
            } else {
              4
            },
        "unexpected end of file"
      );
      Ok(crate::engine::payload::write(output))
    }
    "lookup" => {
      use std::net::ToSocketAddrs;
      let family = args[1].as_u64().unwrap_or(0);
      let addresses: Vec<_> = (args[0].as_str().context("Expected hostname")?, 0)
        .to_socket_addrs()?
        .map(|address| address.ip())
        .filter(|ip| family == 0 || (family == 4) == ip.is_ipv4())
        .map(|ip| json!({"address":ip.to_string(),"family":if ip.is_ipv4() { 4 } else { 6 }}))
        .collect();
      ensure!(!addresses.is_empty(), "No address found");
      Ok(json!(addresses))
    }
    #[cfg(unix)]
    "lookupService" => {
      let address = socket2::SockAddr::from(std::net::SocketAddr::new(
        args[0].as_str().context("Expected address")?.parse()?,
        u16::try_from(args[1].as_u64().context("Expected port")?)?,
      ));
      let (mut host, mut service) = ([0; 1025], [0; 32]);
      let code = unsafe {
        libc::getnameinfo(
          address.as_ptr().cast(),
          address.len(),
          host.as_mut_ptr(),
          host.len() as _,
          service.as_mut_ptr(),
          service.len() as _,
          libc::NI_NAMEREQD,
        )
      };
      ensure!(code == 0, "ENOTFOUND");
      let text = |name: &[libc::c_char]| {
        unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) }
          .to_string_lossy()
          .into_owned()
      };
      Ok(json!([text(&host), text(&service)]))
    }
    "resolve" => {
      #[cfg(any(target_os = "macos", target_os = "linux"))]
      {
        #[link(name = "resolv")]
        unsafe extern "C" {
          #[cfg_attr(target_os = "macos", link_name = "res_9_ninit")]
          #[cfg_attr(target_os = "linux", link_name = "__res_ninit")]
          fn res_ninit(state: *mut u64) -> i32;
          #[cfg(target_os = "macos")]
          #[link_name = "res_9_nsend"]
          fn res_nsend(
            state: *mut u64,
            query: *const u8,
            size: i32,
            answer: *mut u8,
            capacity: i32,
          ) -> i32;
          #[cfg_attr(target_os = "macos", link_name = "res_9_ndestroy")]
          #[cfg_attr(target_os = "linux", link_name = "__res_nclose")]
          fn res_ndestroy(state: *mut u64);
        }
        // glibc 2.34 moved `__res_nsend` into libc as `res_nsend`, so neither name links on
        // every glibc. Look it up once at run time.
        #[cfg(target_os = "linux")]
        let res_nsend = {
          type Nsend = unsafe extern "C" fn(*mut u64, *const u8, i32, *mut u8, i32) -> i32;
          static NSEND: std::sync::OnceLock<Option<Nsend>> = std::sync::OnceLock::new();
          (*NSEND.get_or_init(|| unsafe {
            // A null handle searches the libraries of the process.
            let library = libc::dlopen(c"libresolv.so.2".as_ptr(), libc::RTLD_NOW);
            [c"res_nsend", c"__res_nsend"]
              .into_iter()
              .map(|name| libc::dlsym(library, name.as_ptr()))
              .find(|symbol| !symbol.is_null())
              .map(|symbol| std::mem::transmute::<*mut libc::c_void, Nsend>(symbol))
          }))
          .context("ENOTINITIALIZED")?
        };
        let kind = args[1].as_u64().context("Expected record type")? as u16;
        let mut name = args[0]
          .as_str()
          .context("Expected hostname")?
          .trim_end_matches('.')
          .to_owned();
        if args[5] == true {
          name = match name
            .parse::<std::net::IpAddr>()
            .map_err(|_| anyhow::anyhow!("EINVAL"))?
          {
            std::net::IpAddr::V4(ip) => {
              ip.octets()
                .iter()
                .rev()
                .map(|byte| format!("{byte}."))
                .collect::<String>()
                + "in-addr.arpa"
            }
            std::net::IpAddr::V6(ip) => {
              ip.octets()
                .iter()
                .rev()
                .map(|byte| format!("{:x}.{:x}.", byte & 15, byte >> 4))
                .collect::<String>()
                + "ip6.arpa"
            }
          };
        }
        let mut query = vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        getrandom::fill(&mut query[..2])?;
        for label in name.split('.') {
          ensure!(
            !label.is_empty() && label.len() < 64 && name.len() < 254,
            "EBADNAME"
          );
          query.push(label.len() as u8);
          query.extend_from_slice(label.as_bytes());
        }
        query.extend_from_slice(&[0, (kind >> 8) as u8, kind as u8, 0, 1]);
        // `__res_state` has the same head in BIND, macOS and glibc: retrans, retry, options, nscount at 16 and three sockaddr_in at 20.
        let mut state = [0u64; 128];
        let mut packet = vec![0u8; 65536];
        let size = unsafe {
          ensure!(res_ninit(state.as_mut_ptr()) == 0, "ENOTINITIALIZED");
          let head = state.as_mut_ptr().cast::<u8>();
          if let Some(servers) = args[2].as_array() {
            for (index, server) in servers.iter().take(3).enumerate() {
              let address: std::net::SocketAddrV4 = server.as_str().unwrap_or("").parse()?;
              let mut entry: libc::sockaddr_in = std::mem::zeroed();
              #[cfg(target_os = "macos")]
              {
                entry.sin_len = size_of::<libc::sockaddr_in>() as u8;
              }
              entry.sin_family = libc::AF_INET as _;
              entry.sin_port = address.port().to_be();
              entry.sin_addr.s_addr = u32::from(*address.ip()).to_be();
              head
                .add(20)
                .cast::<libc::sockaddr_in>()
                .add(index)
                .write_unaligned(entry);
            }
            head
              .add(16)
              .cast::<i32>()
              .write(servers.len().min(3) as i32);
          }
          if let Some(seconds) = args[3].as_u64() {
            head.cast::<i32>().write(seconds.clamp(1, 60) as i32);
          }
          if let Some(tries) = args[4].as_u64() {
            head.add(4).cast::<i32>().write(tries.clamp(1, 16) as i32);
          }
          let size = res_nsend(
            state.as_mut_ptr(),
            query.as_ptr(),
            query.len() as i32,
            packet.as_mut_ptr(),
            packet.len() as i32,
          );
          let error = std::io::Error::last_os_error();
          res_ndestroy(state.as_mut_ptr());
          // libresolv fails on SERVFAIL, NOTIMP and REFUSED but leaves that reply in the buffer.
          let replied = packet[..2] == query[..2] && packet[2] & 0x80 != 0;
          ensure!(
            size >= 12 || replied,
            if error.raw_os_error() == Some(libc::ECONNREFUSED) {
              "ECONNREFUSED"
            } else {
              "ETIMEOUT"
            }
          );
          (size.max(12) as usize).min(packet.len())
        };
        let packet = &packet[..size];
        match packet[3] & 15 {
          0 => {}
          1 => bail!("EFORMERR"),
          2 => bail!("ESERVFAIL"),
          3 => bail!("ENOTFOUND"),
          4 => bail!("ENOTIMP"),
          5 => bail!("EREFUSED"),
          _ => bail!("EBADRESP"),
        }
        let read = |at: usize, size: usize| packet.get(at..at + size).context("EBADRESP");
        let short = |at: usize| -> Result<u16> { Ok(u16::from_be_bytes(read(at, 2)?.try_into()?)) };
        let long = |at: usize| -> Result<u32> { Ok(u32::from_be_bytes(read(at, 4)?.try_into()?)) };
        let label = |mut at: usize| -> Result<(String, usize)> {
          let (mut labels, mut end) = (Vec::new(), None);
          for _ in 0..128 {
            let size = *packet.get(at).context("EBADRESP")? as usize;
            if size >= 0xc0 {
              end.get_or_insert(at + 2);
              at = usize::from(short(at)? & 0x3fff);
            } else if size == 0 {
              return Ok((labels.join("."), end.unwrap_or(at + 1)));
            } else {
              labels.push(String::from_utf8_lossy(read(at + 1, size)?).into_owned());
              at += 1 + size;
            }
          }
          bail!("EBADRESP")
        };
        let text = |at: &mut usize| -> Result<String> {
          let size = *packet.get(*at).context("EBADRESP")? as usize;
          let value = String::from_utf8_lossy(read(*at + 1, size)?).into_owned();
          *at += 1 + size;
          Ok(value)
        };
        let mut at = 12;
        for _ in 0..short(4)? {
          at = label(at)?.1 + 4;
        }
        let mut records = Vec::new();
        for _ in 0..short(6)? {
          let start = label(at)?.1 + 10;
          let (ty, ttl, data) = (
            short(start - 10)?,
            long(start - 6)?,
            read(start, short(start - 2)? as usize)?,
          );
          at = start + data.len();
          if kind != 255 && ty != kind {
            continue;
          }
          records.push(match ty {
            1 => json!([
              "A",
              std::net::Ipv4Addr::from(<[u8; 4]>::try_from(data)?).to_string(),
              ttl
            ]),
            28 => json!([
              "AAAA",
              std::net::Ipv6Addr::from(<[u8; 16]>::try_from(data)?).to_string(),
              ttl
            ]),
            2 => json!(["NS", label(start)?.0]),
            5 => json!(["CNAME", label(start)?.0]),
            12 => json!(["PTR", label(start)?.0]),
            15 => json!(["MX", label(start + 2)?.0, short(start)?]),
            16 => {
              let (mut entries, mut next) = (Vec::new(), start);
              while next < at {
                entries.push(text(&mut next)?);
              }
              json!(["TXT", entries])
            }
            33 => json!([
              "SRV",
              label(start + 6)?.0,
              short(start + 4)?,
              short(start)?,
              short(start + 2)?
            ]),
            6 => {
              let (nsname, next) = label(start)?;
              let (hostmaster, next) = label(next)?;
              json!([
                "SOA",
                nsname,
                hostmaster,
                long(next)?,
                long(next + 4)?,
                long(next + 8)?,
                long(next + 12)?,
                long(next + 16)?
              ])
            }
            35 => {
              let mut next = start + 4;
              let (flags, service, regexp) = (text(&mut next)?, text(&mut next)?, text(&mut next)?);
              json!([
                "NAPTR",
                flags,
                service,
                regexp,
                label(next)?.0,
                short(start)?,
                short(start + 2)?
              ])
            }
            52 if data.len() >= 3 => json!([
              "TLSA",
              data[0],
              data[1],
              data[2],
              crate::engine::payload::write(data[3..].to_vec())
            ]),
            257 if data.len() >= 2 => {
              let tag = data.get(2..2 + data[1] as usize).context("EBADRESP")?;
              json!([
                "CAA",
                data[0],
                String::from_utf8_lossy(tag),
                String::from_utf8_lossy(&data[2 + tag.len()..])
              ])
            }
            _ => continue,
          });
        }
        ensure!(!records.is_empty(), "ENODATA");
        Ok(json!(records))
      }
      #[cfg(not(any(target_os = "macos", target_os = "linux")))]
      bail!("ENOTIMP")
    }
    "os.info" => {
      let mut info = json!({"machine":match std::env::consts::ARCH { "aarch64" if cfg!(windows) => "arm64", arch => arch },"release":"","version":"","model":"","speed":0,"totalmem":0,"ppid":null,"user":{"uid":-1,"gid":-1,"username":std::env::var("USERNAME").unwrap_or_default(),"homedir":crate::bundle::home_folder().to_string_lossy(),"shell":null}});
      #[cfg(unix)]
      unsafe {
        use std::ffi::CStr;
        let text =
          |field: *const libc::c_char| CStr::from_ptr(field).to_string_lossy().into_owned();
        let mut name: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut name) == 0 {
          info["release"] = text(name.release.as_ptr()).into();
          info["version"] = text(name.version.as_ptr()).into();
          info["machine"] = text(name.machine.as_ptr()).into();
        }
        info["ppid"] = std::os::unix::process::parent_id().into();
        info["ids"] = json!([
          libc::getuid(),
          libc::geteuid(),
          libc::getgid(),
          libc::getegid()
        ]);
        let mut entry: libc::passwd = std::mem::zeroed();
        let mut buffer = vec![0 as libc::c_char; 16384];
        let mut result = std::ptr::null_mut();
        if libc::getpwuid_r(
          libc::geteuid(),
          &mut entry,
          buffer.as_mut_ptr(),
          buffer.len(),
          &mut result,
        ) == 0
          && !result.is_null()
        {
          info["user"] = json!({"uid":entry.pw_uid,"gid":entry.pw_gid,"username":text(entry.pw_name),"homedir":text(entry.pw_dir),"shell":text(entry.pw_shell)});
        }
      }
      #[cfg(target_os = "macos")]
      {
        info["totalmem"] = sysctl::<u64>("hw.memsize").unwrap_or(0).into();
        info["speed"] = (sysctl::<u64>("hw.cpufrequency").unwrap_or(0) / 1_000_000).into();
        let name = c"machdep.cpu.brand_string";
        let mut buffer = [0u8; 256];
        let mut size = buffer.len();
        if unsafe {
          libc::sysctlbyname(
            name.as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
          )
        } == 0
        {
          info["model"] = String::from_utf8_lossy(&buffer[..size])
            .trim_end_matches('\0')
            .into();
        }
      }
      #[cfg(target_os = "linux")]
      {
        info["totalmem"] = meminfo("MemTotal").into();
        let cpu = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let field = |key: &str| {
          cpu.lines().find_map(|line| {
            line
              .strip_prefix(key)?
              .trim_start()
              .strip_prefix(':')
              .map(str::trim)
          })
        };
        info["model"] = field("model name").unwrap_or("").into();
        info["speed"] = field("cpu MHz")
          .and_then(|value| value.parse::<f64>().ok())
          .map_or(0, |value| value as u64)
          .into();
      }
      #[cfg(windows)]
      {
        info["totalmem"] = win::memory().total.into();
        info["model"] = std::env::var("PROCESSOR_IDENTIFIER")
          .unwrap_or_default()
          .into();
        let mut version: win::Version = unsafe { std::mem::zeroed() };
        version.size = size_of::<win::Version>() as u32;
        if unsafe { win::RtlGetVersion(&mut version) } == 0 {
          use windows::{Win32::System::Registry::*, core::w};
          info["release"] = format!("{}.{}.{}", version.major, version.minor, version.build).into();
          // As libuv: the product name, with the service pack.
          let mut name = [0u16; 256];
          let mut size = size_of_val(&name) as u32;
          let mut product = if unsafe {
            RegGetValueW(
              HKEY_LOCAL_MACHINE,
              w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
              w!("ProductName"),
              RRF_RT_REG_SZ,
              None,
              Some(name.as_mut_ptr().cast()),
              Some(&mut size),
            )
          }
          .is_ok()
          {
            String::from_utf16_lossy(&name[..(size as usize / 2).saturating_sub(1)])
          } else {
            "Windows".into()
          };
          // The registry says Windows 10 on Windows 11 too.
          if version.build >= 22000
            && let Some(rest) = product.strip_prefix("Windows 10")
          {
            product = format!("Windows 11{rest}");
          }
          let pack = &version.service_pack;
          let pack = String::from_utf16_lossy(
            &pack[..pack.iter().position(|&c| c == 0).unwrap_or(pack.len())],
          );
          if !pack.is_empty() {
            product = format!("{product} {pack}");
          }
          info["version"] = product.into();
        }
        let mut basic: win::Basic = unsafe { std::mem::zeroed() };
        if unsafe {
          win::NtQueryInformationProcess(
            win::GetCurrentProcess(),
            0,
            &mut basic,
            size_of::<win::Basic>() as u32,
            std::ptr::null_mut(),
          )
        } == 0
        {
          info["ppid"] = basic.parent.into();
        }
      }
      Ok(info)
    }
    "os.freemem" => {
      #[cfg(target_os = "macos")]
      return Ok(json!(
        sysctl::<u32>("vm.page_free_count").unwrap_or(0) as u64
          * unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64
      ));
      #[cfg(target_os = "linux")]
      return Ok(json!(meminfo("MemAvailable")));
      #[cfg(windows)]
      return Ok(json!(win::memory().available));
    }
    "os.uptime" => {
      #[cfg(target_os = "macos")]
      return Ok(json!(sysctl::<libc::timeval>("kern.boottime").map_or(
        0,
        |boot| {
          std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |now| now.as_secs() as i64 - boot.tv_sec)
        }
      )));
      #[cfg(target_os = "linux")]
      return Ok(json!(
        std::fs::read_to_string("/proc/uptime")
          .ok()
          .and_then(|text| text.split_whitespace().next()?.parse::<f64>().ok())
          .unwrap_or(0.)
      ));
      #[cfg(windows)]
      return Ok(json!(unsafe { win::GetTickCount64() } / 1000));
    }
    // For each CPU: the user, nice, system, idle and irq times in ms, and the speed in MHz.
    "os.cpus" => {
      #[cfg(target_os = "linux")]
      {
        let stat = std::fs::read_to_string("/proc/stat").unwrap_or_default();
        let ticks = 1000 / unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
        let cpus = stat.lines().filter_map(|line| {
          let (name, times) = line.split_once(' ')?;
          let index = name.strip_prefix("cpu")?.parse::<u32>().ok()?;
          let mut times = times
            .split(' ')
            .map(|time| time.parse().unwrap_or(0) * ticks);
          let [user, nice, system, idle, _, irq] =
            std::array::from_fn(|_| times.next().unwrap_or(0));
          let speed = format!("/sys/devices/system/cpu/cpu{index}/cpufreq/scaling_cur_freq");
          let speed = std::fs::read_to_string(speed).ok();
          let speed = speed.and_then(|speed| speed.trim().parse::<u64>().ok());
          Some(json!([
            user,
            nice,
            system,
            idle,
            irq,
            speed.unwrap_or(0) / 1000
          ]))
        });
        Ok(cpus.collect())
      }
      #[cfg(not(target_os = "linux"))]
      Ok(json!([]))
    }
    "os.loadavg" => {
      #[cfg(windows)]
      return Ok(json!([0, 0, 0]));
      #[cfg(unix)]
      unsafe {
        let mut load = [0f64; 3];
        libc::getloadavg(load.as_mut_ptr(), 3);
        Ok(json!(load))
      }
    }
    "os.interfaces" => {
      // As libuv: the unicast addresses of the adapters that are up, by their friendly names.
      #[cfg(windows)]
      unsafe {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        use windows::Win32::{
          NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
          Networking::WinSock::*,
        };
        let mut size = 16384u32;
        let mut buffer = Vec::<u64>::new();
        loop {
          buffer.resize(size.div_ceil(8) as usize, 0);
          match GetAdaptersAddresses(
            u32::from(AF_UNSPEC.0),
            GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER,
            None,
            Some(buffer.as_mut_ptr().cast()),
            &mut size,
          ) {
            0 => break,
            // ERROR_BUFFER_OVERFLOW gives the size, and the list can grow before the next call.
            111 => {}
            // ERROR_NO_DATA: no adapters.
            232 => return Ok(json!({})),
            code => return Err(std::io::Error::from_raw_os_error(code as i32).into()),
          }
        }
        let mut result = serde_json::Map::new();
        let mut adapter = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while let Some(item) = adapter.as_ref() {
          adapter = item.Next;
          if item.OperStatus != IfOperStatusUp {
            continue;
          }
          let name = item.FriendlyName.to_string().unwrap_or_default();
          let mac = if item.PhysicalAddressLength == 6 {
            &item.PhysicalAddress[..6]
          } else {
            &[0; 6]
          }
          .iter()
          .map(|byte| format!("{byte:02x}"))
          .collect::<Vec<_>>()
          .join(":");
          let mut unicast = item.FirstUnicastAddress;
          while let Some(entry) = unicast.as_ref() {
            unicast = entry.Next;
            let socket = entry.Address.lpSockaddr;
            let prefix = u32::from(entry.OnLinkPrefixLength);
            let (address, netmask, scope) = match (*socket).sa_family {
              AF_INET => (
                IpAddr::from(Ipv4Addr::from(u32::from_be(
                  (*socket.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr,
                ))),
                IpAddr::from(Ipv4Addr::from(
                  u32::MAX.checked_shl(32 - prefix.min(32)).unwrap_or(0),
                )),
                None,
              ),
              AF_INET6 => {
                let socket = &*socket.cast::<SOCKADDR_IN6>();
                (
                  IpAddr::from(Ipv6Addr::from(socket.sin6_addr.u.Byte)),
                  IpAddr::from(Ipv6Addr::from(
                    u128::MAX.checked_shl(128 - prefix.min(128)).unwrap_or(0),
                  )),
                  Some(socket.Anonymous.sin6_scope_id),
                )
              }
              _ => continue,
            };
            let mut entry = json!({"address":address.to_string(),"netmask":netmask.to_string(),"family":if address.is_ipv4() { "IPv4" } else { "IPv6" },"mac":mac,"internal":item.IfType == IF_TYPE_SOFTWARE_LOOPBACK,"cidr":format!("{address}/{prefix}")});
            if let Some(scope) = scope {
              entry["scopeid"] = scope.into();
            }
            if let Value::Array(list) = result.entry(&name).or_insert_with(|| json!([])) {
              list.push(entry);
            }
          }
        }
        Ok(Value::Object(result))
      }
      #[cfg(unix)]
      unsafe {
        let mut result = serde_json::Map::new();
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        let ip = |address: *const libc::sockaddr| -> Option<(IpAddr, u32)> {
          if address.is_null() {
            return None;
          }
          match (*address).sa_family as i32 {
            libc::AF_INET => Some((
              IpAddr::V4(Ipv4Addr::from(u32::from_be(
                (*address.cast::<libc::sockaddr_in>()).sin_addr.s_addr,
              ))),
              0,
            )),
            libc::AF_INET6 => {
              let address = &*address.cast::<libc::sockaddr_in6>();
              Some((
                IpAddr::V6(Ipv6Addr::from(address.sin6_addr.s6_addr)),
                address.sin6_scope_id,
              ))
            }
            _ => None,
          }
        };
        let mut list = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 {
          return Err(std::io::Error::last_os_error().into());
        }
        let mut macs = std::collections::HashMap::new();
        let mut entries = Vec::new();
        let mut node = list;
        while let Some(item) = node.as_ref() {
          node = item.ifa_next;
          if item.ifa_addr.is_null() {
            continue;
          }
          let name = std::ffi::CStr::from_ptr(item.ifa_name)
            .to_string_lossy()
            .into_owned();
          #[cfg(target_os = "macos")]
          if (*item.ifa_addr).sa_family as i32 == libc::AF_LINK {
            let link = &*item.ifa_addr.cast::<libc::sockaddr_dl>();
            if link.sdl_alen == 6 {
              let data = link
                .sdl_data
                .as_ptr()
                .add(link.sdl_nlen as usize)
                .cast::<u8>();
              macs.insert(name, std::slice::from_raw_parts(data, 6).to_vec());
            }
            continue;
          }
          #[cfg(target_os = "linux")]
          if (*item.ifa_addr).sa_family as i32 == libc::AF_PACKET {
            let link = &*item.ifa_addr.cast::<libc::sockaddr_ll>();
            if link.sll_halen == 6 {
              macs.insert(name, link.sll_addr[..6].to_vec());
            }
            continue;
          }
          if let Some((address, scope)) = ip(item.ifa_addr) {
            entries.push((
              name,
              address,
              scope,
              ip(item.ifa_netmask).map(|(mask, _)| mask),
              item.ifa_flags & libc::IFF_LOOPBACK as u32 != 0,
            ));
          }
        }
        libc::freeifaddrs(list);
        for (name, address, scope, netmask, internal) in entries {
          let netmask = netmask.unwrap_or(if address.is_ipv4() {
            Ipv4Addr::UNSPECIFIED.into()
          } else {
            Ipv6Addr::UNSPECIFIED.into()
          });
          let prefix = match netmask {
            IpAddr::V4(mask) => u32::from(mask).count_ones(),
            IpAddr::V6(mask) => u128::from(mask).count_ones(),
          };
          let mac = macs.get(&name).map_or("00:00:00:00:00:00".into(), |mac| {
            mac
              .iter()
              .map(|byte| format!("{byte:02x}"))
              .collect::<Vec<_>>()
              .join(":")
          });
          let mut entry = json!({"address":address.to_string(),"netmask":netmask.to_string(),"family":if address.is_ipv4() { "IPv4" } else { "IPv6" },"mac":mac,"internal":internal,"cidr":format!("{address}/{prefix}")});
          if address.is_ipv6() {
            entry["scopeid"] = scope.into();
          }
          if let Value::Array(list) = result.entry(name).or_insert_with(|| json!([])) {
            list.push(entry);
          }
        }
        Ok(Value::Object(result))
      }
    }
    "process.abort" => std::process::abort(),
    "process.memory" => {
      #[cfg(target_os = "macos")]
      unsafe {
        let mut info: libc::proc_taskinfo = std::mem::zeroed();
        let size = size_of::<libc::proc_taskinfo>() as i32;
        Ok(json!(if libc::proc_pidinfo(
          std::process::id() as i32,
          libc::PROC_PIDTASKINFO,
          0,
          (&raw mut info).cast(),
          size
        ) == size
        {
          info.pti_resident_size
        } else {
          0
        }))
      }
      #[cfg(target_os = "linux")]
      return Ok(json!(
        std::fs::read_to_string("/proc/self/statm")
          .ok()
          .and_then(|text| text.split_whitespace().nth(1)?.parse::<u64>().ok())
          .unwrap_or(0)
          * unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64
      ));
      #[cfg(windows)]
      unsafe {
        let mut counters: win::Counters = std::mem::zeroed();
        counters.size = size_of::<win::Counters>() as u32;
        win::K32GetProcessMemoryInfo(win::GetCurrentProcess(), &mut counters, counters.size);
        Ok(json!(counters.working_set))
      }
    }
    "process.resourceUsage" | "process.cpu" => {
      #[cfg(unix)]
      {
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) };
        // `tv_usec` is `i32` on macOS and `i64` on Linux.
        #[allow(clippy::useless_conversion)]
        let micros = |time: libc::timeval| time.tv_sec * 1_000_000 + i64::from(time.tv_usec);
        let (user, system) = (micros(usage.ru_utime), micros(usage.ru_stime));
        if op == "process.cpu" {
          return Ok(json!({"user":user,"system":system}));
        }
        Ok(
          json!({"userCPUTime":user,"systemCPUTime":system,"maxRSS":usage.ru_maxrss / if cfg!(target_os = "macos") { 1024 } else { 1 },"sharedMemorySize":usage.ru_ixrss,"unsharedDataSize":usage.ru_idrss,"unsharedStackSize":usage.ru_isrss,"minorPageFault":usage.ru_minflt,"majorPageFault":usage.ru_majflt,"swappedOut":usage.ru_nswap,"fsRead":usage.ru_inblock,"fsWrite":usage.ru_oublock,"ipcSent":usage.ru_msgsnd,"ipcReceived":usage.ru_msgrcv,"signalsCount":usage.ru_nsignals,"voluntaryContextSwitches":usage.ru_nvcsw,"involuntaryContextSwitches":usage.ru_nivcsw}),
        )
      }
      #[cfg(windows)]
      unsafe {
        let (mut creation, mut exit, mut kernel, mut user) = (0, 0, 0, 0);
        let process = win::GetCurrentProcess();
        win::GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user);
        let (user, system) = (user / 10, kernel / 10);
        if op == "process.cpu" {
          return Ok(json!({"user":user,"system":system}));
        }
        // As libuv: all page faults are major, and the I/O counts are operations.
        let mut counters: win::Counters = std::mem::zeroed();
        counters.size = size_of::<win::Counters>() as u32;
        win::K32GetProcessMemoryInfo(process, &mut counters, counters.size);
        let mut io = [0u64; 6];
        win::GetProcessIoCounters(process, &mut io);
        Ok(
          json!({"userCPUTime":user,"systemCPUTime":system,"maxRSS":counters.peak / 1024,"sharedMemorySize":0,"unsharedDataSize":0,"unsharedStackSize":0,"minorPageFault":0,"majorPageFault":counters.faults,"swappedOut":0,"fsRead":io[0],"fsWrite":io[1],"ipcSent":0,"ipcReceived":0,"signalsCount":0,"voluntaryContextSwitches":0,"involuntaryContextSwitches":0}),
        )
      }
    }
    // The CPU time of the calling thread, in microseconds.
    "process.threadCpu" => {
      #[cfg(target_vendor = "apple")]
      unsafe {
        let thread = libc::pthread_mach_thread_np(libc::pthread_self());
        let mut info: libc::thread_basic_info = std::mem::zeroed();
        let mut count = (size_of::<libc::thread_basic_info>() / size_of::<libc::integer_t>()) as _;
        let result = libc::thread_info(
          thread,
          libc::THREAD_BASIC_INFO as _,
          (&raw mut info).cast(),
          &mut count,
        );
        ensure!(result == 0, "thread_info failed");
        let micros = |time: libc::time_value_t| {
          i64::from(time.seconds) * 1_000_000 + i64::from(time.microseconds)
        };
        Ok(json!({"user":micros(info.user_time),"system":micros(info.system_time)}))
      }
      #[cfg(all(unix, not(target_vendor = "apple")))]
      {
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        unsafe { libc::getrusage(libc::RUSAGE_THREAD, &mut usage) };
        let micros = |time: libc::timeval| time.tv_sec * 1_000_000 + time.tv_usec;
        Ok(json!({"user":micros(usage.ru_utime),"system":micros(usage.ru_stime)}))
      }
      #[cfg(windows)]
      unsafe {
        let (mut creation, mut exit, mut kernel, mut user) = (0, 0, 0, 0);
        win::GetThreadTimes(
          win::GetCurrentThread(),
          &mut creation,
          &mut exit,
          &mut kernel,
          &mut user,
        );
        Ok(json!({"user":user / 10,"system":kernel / 10}))
      }
    }
    "umask" => {
      #[cfg(unix)]
      unsafe {
        let mask = args[0].as_u64().unwrap_or(0) as libc::mode_t;
        let old = libc::umask(mask);
        if args[0].is_null() {
          libc::umask(old);
        }
        Ok(json!(old))
      }
      #[cfg(windows)]
      return Ok(json!(0));
    }
    "os.priority" => {
      #[cfg(unix)]
      unsafe {
        let pid = args[0].as_i64().unwrap_or(0) as libc::id_t;
        if let Some(priority) = args[1].as_i64() {
          if libc::setpriority(libc::PRIO_PROCESS, pid, priority as libc::c_int) != 0 {
            return Err(std::io::Error::last_os_error().into());
          }
          return Ok(Value::Null);
        }
        // -1 is a valid priority, so only errno tells a failure apart.
        #[cfg(target_os = "macos")]
        {
          *libc::__error() = 0;
        }
        #[cfg(target_os = "linux")]
        {
          *libc::__errno_location() = 0;
        }
        let priority = libc::getpriority(libc::PRIO_PROCESS, pid);
        let error = std::io::Error::last_os_error();
        if priority == -1 && error.raw_os_error() != Some(0) {
          return Err(error.into());
        }
        Ok(json!(priority))
      }
      // The priority classes, mapped as libuv does.
      #[cfg(windows)]
      unsafe {
        use windows::Win32::{Foundation::*, System::Threading::*};
        let pid = args[0].as_i64().unwrap_or(0) as u32;
        let priority = args[1].as_i64();
        let process = if pid == 0 {
          GetCurrentProcess()
        } else {
          let access = if priority.is_some() {
            PROCESS_SET_INFORMATION
          } else {
            PROCESS_QUERY_LIMITED_INFORMATION
          };
          OpenProcess(access, false, pid).map_err(|error| {
            if error.code() == ERROR_INVALID_PARAMETER.to_hresult() {
              std::io::Error::from_raw_os_error(super::NO_PROCESS)
            } else {
              error.into()
            }
          })?
        };
        let result = match priority {
          Some(priority) => SetPriorityClass(
            process,
            match priority {
              ..-14 => REALTIME_PRIORITY_CLASS,
              -14..-7 => HIGH_PRIORITY_CLASS,
              -7..0 => ABOVE_NORMAL_PRIORITY_CLASS,
              0..10 => NORMAL_PRIORITY_CLASS,
              10..19 => BELOW_NORMAL_PRIORITY_CLASS,
              _ => IDLE_PRIORITY_CLASS,
            },
          )
          .map(|()| Value::Null)
          .map_err(std::io::Error::from),
          None => match PROCESS_CREATION_FLAGS(GetPriorityClass(process)) {
            PROCESS_CREATION_FLAGS(0) => Err(std::io::Error::last_os_error()),
            REALTIME_PRIORITY_CLASS => Ok(json!(-20)),
            HIGH_PRIORITY_CLASS => Ok(json!(-14)),
            ABOVE_NORMAL_PRIORITY_CLASS => Ok(json!(-7)),
            NORMAL_PRIORITY_CLASS => Ok(json!(0)),
            BELOW_NORMAL_PRIORITY_CLASS => Ok(json!(10)),
            _ => Ok(json!(19)),
          },
        };
        if pid != 0 {
          let _ = CloseHandle(process);
        }
        Ok(result?)
      }
    }
    // As in Node.js, a terminal without a size has 0 columns and rows.
    "tty.size" => {
      #[cfg(unix)]
      unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        if libc::ioctl(
          args[0].as_i64().unwrap_or(1) as i32,
          libc::TIOCGWINSZ,
          &mut size,
        ) == 0
        {
          return Ok(json!([size.ws_col, size.ws_row]));
        }
      }
      #[cfg(windows)]
      unsafe {
        use windows::Win32::System::Console::*;
        let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
        if let Ok(handle) = GetStdHandle(if args[0] == 2 {
          STD_ERROR_HANDLE
        } else {
          STD_OUTPUT_HANDLE
        }) && GetConsoleScreenBufferInfo(handle, &mut info).is_ok()
        {
          let window = info.srWindow;
          return Ok(json!([
            window.Right - window.Left + 1,
            window.Bottom - window.Top + 1
          ]));
        }
      }
      Ok(Value::Null)
    }
    // Replaces the process with the program, which gets stdin, stdout and stderr. Only an error comes back.
    #[cfg(unix)]
    "process.execve" => unsafe {
      let text = |value: &Value| {
        std::ffi::CString::new(value.as_str().unwrap_or_default()).context("Expected text")
      };
      let list = |value: &Value| {
        value.as_array().map_or(Ok(Vec::new()), |items| {
          items.iter().map(text).collect::<Result<Vec<_>>>()
        })
      };
      let pointers = |items: &[std::ffi::CString]| {
        items
          .iter()
          .map(|item| item.as_ptr())
          .chain(std::iter::once(std::ptr::null()))
          .collect::<Vec<_>>()
      };
      let (file, args, env) = (text(&args[0])?, list(&args[1])?, list(&args[2])?);
      for fd in 0..3 {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags != -1 {
          libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC);
        }
      }
      libc::execve(
        file.as_ptr(),
        pointers(&args).as_ptr(),
        pointers(&env).as_ptr(),
      );
      let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
      Ok(json!({
        "errno": errno,
        "message": std::ffi::CStr::from_ptr(libc::strerror(errno)).to_string_lossy(),
      }))
    },
    // As in Node.js, the groups always hold the effective group.
    #[cfg(unix)]
    "process.groups" => unsafe {
      let mut groups = vec![0; libc::getgroups(0, std::ptr::null_mut()).max(0) as usize];
      let count = libc::getgroups(groups.len() as _, groups.as_mut_ptr());
      groups.truncate(count.max(0) as usize);
      let effective = libc::getegid();
      if !groups.contains(&effective) {
        groups.push(effective);
      }
      Ok(json!(groups))
    },
    // Sets a user or group id. Names are looked up. An unknown name gives `{"unknown": name}`.
    #[cfg(unix)]
    "process.setid" => unsafe {
      let user = |value: &Value| -> Result<Option<libc::uid_t>> {
        let Some(name) = value.as_str() else {
          return Ok(Some(value.as_u64().context("Expected id")? as libc::uid_t));
        };
        let mut buffer = vec![0 as libc::c_char; 16384];
        let (mut entry, mut result): (libc::passwd, _) = (std::mem::zeroed(), std::ptr::null_mut());
        let name = std::ffi::CString::new(name)?;
        libc::getpwnam_r(
          name.as_ptr(),
          &mut entry,
          buffer.as_mut_ptr(),
          buffer.len(),
          &mut result,
        );
        Ok((!result.is_null()).then_some(entry.pw_uid))
      };
      let group = |value: &Value| -> Result<Option<libc::gid_t>> {
        let Some(name) = value.as_str() else {
          return Ok(Some(value.as_u64().context("Expected id")? as libc::gid_t));
        };
        let mut buffer = vec![0 as libc::c_char; 16384];
        let (mut entry, mut result): (libc::group, _) = (std::mem::zeroed(), std::ptr::null_mut());
        let name = std::ffi::CString::new(name)?;
        libc::getgrnam_r(
          name.as_ptr(),
          &mut entry,
          buffer.as_mut_ptr(),
          buffer.len(),
          &mut result,
        );
        Ok((!result.is_null()).then_some(entry.gr_gid))
      };
      let unknown = |value: &Value| Ok(json!({ "unknown": value }));
      let result = match args[0].as_str().unwrap_or_default() {
        kind @ ("setuid" | "seteuid") => {
          let Some(id) = user(&args[1])? else {
            return unknown(&args[1]);
          };
          if kind == "setuid" {
            libc::setuid(id)
          } else {
            libc::seteuid(id)
          }
        }
        kind @ ("setgid" | "setegid") => {
          let Some(id) = group(&args[1])? else {
            return unknown(&args[1]);
          };
          if kind == "setgid" {
            libc::setgid(id)
          } else {
            libc::setegid(id)
          }
        }
        "setgroups" => {
          let mut ids = Vec::new();
          for value in args[1].as_array().context("Expected groups")? {
            let Some(id) = group(value)? else {
              return unknown(value);
            };
            ids.push(id);
          }
          libc::setgroups(ids.len() as _, ids.as_ptr())
        }
        "initgroups" => {
          let Some(id) = user(&args[1])? else {
            return unknown(&args[1]);
          };
          let Some(extra) = group(&args[2])? else {
            return unknown(&args[2]);
          };
          let Some(entry) = libc::getpwuid(id).as_ref() else {
            return unknown(&args[1]);
          };
          libc::initgroups(entry.pw_name, extra as _)
        }
        kind => bail!("Unknown id kind {kind}"),
      };
      if result != 0 {
        return Err(std::io::Error::last_os_error().into());
      }
      Ok(Value::Null)
    },
    // The raw mode of libuv for the terminal of stdin. The first mode comes back at exit.
    "tty.raw" => {
      #[cfg(unix)]
      unsafe {
        static SAVED: std::sync::Mutex<Option<libc::termios>> = std::sync::Mutex::new(None);
        extern "C" fn reset() {
          if let Ok(saved) = SAVED.try_lock()
            && let Some(mode) = *saved
          {
            unsafe { libc::tcsetattr(0, libc::TCSADRAIN, &mode) };
          }
        }
        let mut saved = SAVED.lock().unwrap();
        if saved.is_none() {
          let mut mode = std::mem::zeroed();
          if libc::tcgetattr(0, &mut mode) != 0 {
            return Err(std::io::Error::last_os_error().into());
          }
          *saved = Some(mode);
          libc::atexit(reset);
        }
        let mut mode = saved.unwrap();
        if args[0] == true {
          mode.c_iflag &= !(libc::BRKINT | libc::ICRNL | libc::INPCK | libc::ISTRIP | libc::IXON);
          mode.c_oflag |= libc::ONLCR;
          mode.c_cflag |= libc::CS8;
          mode.c_lflag &= !(libc::ECHO | libc::ICANON | libc::IEXTEN | libc::ISIG);
          mode.c_cc[libc::VMIN] = 1;
          mode.c_cc[libc::VTIME] = 0;
        }
        if libc::tcsetattr(0, libc::TCSADRAIN, &mode) != 0 {
          return Err(std::io::Error::last_os_error().into());
        }
      }
      #[cfg(windows)]
      unsafe {
        use windows::Win32::System::Console::*;
        let handle = GetStdHandle(STD_INPUT_HANDLE)?;
        let mut mode = CONSOLE_MODE::default();
        GetConsoleMode(handle, &mut mode)?;
        let line = ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT;
        SetConsoleMode(
          handle,
          if args[0] == true {
            mode & !line | ENABLE_WINDOW_INPUT | ENABLE_VIRTUAL_TERMINAL_INPUT
          } else {
            mode & !ENABLE_VIRTUAL_TERMINAL_INPUT | line
          },
        )?;
      }
      Ok(Value::Null)
    }
    "isatty" => {
      use std::io::IsTerminal;
      let fd = args[0].as_u64();
      let terminal = match fd {
        Some(0) => std::io::stdin().is_terminal(),
        Some(1) => std::io::stdout().is_terminal(),
        Some(2) => std::io::stderr().is_terminal(),
        _ => false,
      };
      // The classic console shows ANSI escape codes only in this mode. Windows Terminal turns it on itself.
      #[cfg(windows)]
      if terminal && fd != Some(0) {
        use windows::Win32::System::Console::*;
        unsafe {
          let output = if fd == Some(2) {
            STD_ERROR_HANDLE
          } else {
            STD_OUTPUT_HANDLE
          };
          let mut mode = CONSOLE_MODE::default();
          if let Ok(handle) = GetStdHandle(output)
            && GetConsoleMode(handle, &mut mode).is_ok()
          {
            let _ = SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
          }
        }
      }
      Ok(json!(terminal))
    }
    _ => bail!("Unsupported Node operation: {op}"),
  }
}

pub(crate) fn digest(
  api: &std::rc::Rc<crate::engine::LightJs>,
  ctx: crate::engine::Ptr,
  args: &[crate::engine::Ptr],
) -> Result<crate::engine::Ptr> {
  use crate::engine::{encoding::arg, value::Data};
  let name = api
    .wtf_text(arg(args, 0))
    .and_then(|name| std::str::from_utf8(name).ok())
    .context("Expected a digest name")?;
  let mut hasher = Hasher::new(name, api.view(ctx, arg(args, 2)))?;
  hasher.update(api.view(ctx, arg(args, 1)).context("Expected bytes")?);
  Ok(api.add(ctx, Data::Bytes(hasher.digest())))
}

#[cfg(test)]
mod tests {
  use super::{Codec, Hasher};

  #[test]
  fn shake() {
    let hex = |name: &str, data: &[u8], length: Option<usize>| {
      let mut hasher = Hasher::new(name, None).unwrap();
      for part in data.chunks(77) {
        hasher.update(part);
      }
      let hasher = if let Some(length) = length {
        hasher.length(length)
      } else {
        hasher
      };
      hasher
        .digest()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
    };
    assert_eq!(
      hex("shake128", b"", None),
      "7f9c2ba4e88f827d616045507605853e"
    );
    assert_eq!(
      hex("shake256", b"", None),
      "46b9dd2b0ba88d13233b3feb743eeb243fcd52ea62b81b82b50c27646ed5762f"
    );
    assert!(hex("shake128", &[7; 300], Some(200)).ends_with("e833a49df8cb0c8deea41aa73d8ef5fb"));
    assert!(hex("shake128", b"abc", Some(0)).is_empty());
  }

  fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
      .step_by(2)
      .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
      .collect()
  }

  // Frames from Node.js `zlib.zstdCompressSync`. The second one has a checksum.
  const HELLO: &str = "28b52ffd20176500003068656c6c6f200100994b11";
  const WORLD: &str = "28b52ffd2405290000776f726c64ef51ee66";
  // 1 MiB of `a` with a 1 MiB window and no content size.
  const LARGE: &str = "28b52ffd00505400001061610100fbff39c00202001061020010610200106102001061020010610200106103001061";

  // Writes the input in pieces of `step` bytes and gives the output, whether the stream ended, and the bytes read.
  fn decode(
    input: &[u8],
    step: usize,
    window: u64,
    limit: usize,
  ) -> anyhow::Result<(Vec<u8>, bool, usize)> {
    let mut codec = Codec::new("zstd", true, None, Some(window), None)?;
    let (mut output, mut ended, mut total) = (Vec::new(), false, 0);
    for piece in input.chunks(step) {
      let mut piece = piece;
      loop {
        let (out, read) = codec.write(piece, 0, &mut ended, limit)?;
        assert!(out.len() <= limit);
        (total, piece) = (total + read, &piece[read..]);
        output.extend(&out);
        if out.len() < limit || ended && !piece.is_empty() {
          break;
        }
      }
    }
    Ok((output, ended, total))
  }

  #[test]
  fn zstd_frames_decode_in_any_pieces() {
    let input = [bytes(HELLO), bytes(WORLD)].concat();
    for step in [1, 2, 5, input.len()] {
      let (output, ended, read) = decode(&input, step, 27, 1 << 20).unwrap();
      assert_eq!(
        (output.as_slice(), ended, read),
        (
          b"hello hello hello helloworld".as_slice(),
          true,
          input.len()
        )
      );
    }
    // A skippable frame, and a large frame in output pieces of 64 KiB.
    let skippable = [0x50, 0x2a, 0x4d, 0x18, 3, 0, 0, 0, 1, 2, 3];
    let (output, ended, _) =
      decode(&[&skippable[..], &bytes(LARGE)].concat(), 7, 27, 64 << 10).unwrap();
    assert!(ended && output.len() == 1 << 20 && output.iter().all(|byte| *byte == b'a'));
  }

  #[test]
  fn zstd_errors_and_ends_match_node() {
    let error = |input: &[u8], window| decode(input, 3, window, 1 << 20).unwrap_err().to_string();
    let hello = bytes(HELLO);
    // A cut stream does not end.
    for cut in [3, hello.len() - 3] {
      assert!(!decode(&hello[..cut], 1, 27, 1 << 20).unwrap().1);
    }
    let mut world = bytes(WORLD);
    *world.last_mut().unwrap() ^= 1;
    assert_eq!(error(&world, 27), "Restored data doesn't match checksum");
    assert_eq!(
      error(&bytes(LARGE), 19),
      "Frame requires too much memory for decoding"
    );
    assert_eq!(
      decode(&bytes(LARGE), 64, 20, 1 << 20).unwrap().0.len(),
      1 << 20
    );
    assert_eq!(error(b"hello world", 27), "Unknown frame descriptor");
    assert_eq!(
      error(&bytes("28b52ffd2005ffffffffff"), 27),
      "Data corruption detected"
    );
    // Data after a frame that starts no frame is junk: the stream ends and does not read it.
    let input = [hello.as_slice(), b"junk"].concat();
    let (output, ended, read) = decode(&input, input.len(), 27, 1 << 20).unwrap();
    assert_eq!((output.len(), ended, read), (23, true, hello.len()));
    // At the end, a part of a frame magic after a frame is junk too.
    let input = [hello.as_slice(), &[0x28, 0xb5, 0x2f]].concat();
    let mut codec = Codec::new("zstd", true, None, Some(27), None).unwrap();
    let mut ended = false;
    let (output, read) = codec.write(&input, 2, &mut ended, 1 << 20).unwrap();
    assert_eq!((output.len(), ended, read), (23, true, hello.len()));
  }

  #[test]
  fn zstd_input_waits_for_small_outputs() {
    let (output, ended, read) = decode(&bytes(HELLO).repeat(100), usize::MAX, 27, 16).unwrap();
    assert_eq!(output, b"hello hello hello hello".repeat(100));
    assert!(ended && read == 100 * bytes(HELLO).len());
  }
}
