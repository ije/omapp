//! Reads the images that libghostty-vt does not know: Sixel, and the inline images of iTerm2 (OSC 1337).

use std::ops::Range;

/// The limits of the image storage of libghostty-vt: a side in pixels, and the bytes of all images of a screen.
pub const SIDE: u32 = 10_000;
pub const LIMIT: usize = 64 << 20;
/// The count of color registers of a Sixel image.
pub const COLORS: usize = 1024;

// The first 16 color registers of a VT340, in percent.
const PALETTE: [[u32; 3]; 16] = [
  [0, 0, 0],
  [20, 20, 80],
  [80, 13, 13],
  [20, 80, 20],
  [80, 20, 80],
  [20, 80, 80],
  [80, 80, 20],
  [53, 53, 53],
  [26, 26, 26],
  [33, 33, 60],
  [60, 26, 26],
  [33, 60, 33],
  [60, 33, 60],
  [33, 60, 60],
  [60, 60, 33],
  [80, 80, 80],
];

/// Decodes a Sixel image while its data arrives.
pub struct Sixel {
  /// The program wants the pixels that it does not set to keep what is on the screen.
  pub transparent: bool,
  colors: Vec<[u8; 4]>,
  color: [u8; 4],
  /// RGBA pixels in rows of `stride`.
  pixels: Vec<[u8; 4]>,
  stride: usize,
  x: usize,
  y: usize,
  /// The end of the pixels that are set, and the size that the raster attributes give.
  end: [usize; 2],
  raster: [usize; 2],
  repeat: usize,
  /// The command that takes numbers, or 0.
  command: u8,
  numbers: [u32; 5],
  count: usize,
}

fn percent([r, g, b]: [u32; 3]) -> [u8; 4] {
  let [r, g, b] = [r, g, b].map(|part| ((part.min(100) * 255 + 50) / 100) as u8);
  [r, g, b, 255]
}

impl Sixel {
  pub fn new(transparent: bool) -> Self {
    let mut colors = vec![[0, 0, 0, 255]; COLORS];
    for (color, from) in colors.iter_mut().zip(PALETTE) {
      *color = percent(from);
    }
    Self {
      transparent,
      color: colors[0],
      colors,
      pixels: Vec::new(),
      stride: 0,
      x: 0,
      y: 0,
      end: [0; 2],
      raster: [0; 2],
      repeat: 1,
      command: 0,
      numbers: [0; 5],
      count: 0,
    }
  }

  pub fn feed(&mut self, data: &[u8]) {
    for &byte in data {
      match byte {
        b'?'..=b'~' => {
          if self.command != 0 {
            self.run();
          }
          let count = std::mem::replace(&mut self.repeat, 1).min(SIDE as usize - self.x);
          let bits = byte - b'?';
          if bits != 0 && count > 0 {
            self.draw(bits, count);
          }
          self.x += count;
        }
        b'0'..=b'9' if self.command != 0 => {
          let number = &mut self.numbers[self.count];
          *number = number
            .saturating_mul(10)
            .saturating_add(u32::from(byte - b'0'));
        }
        b';' if self.command != 0 => self.count = (self.count + 1).min(4),
        b'#' | b'!' | b'"' => {
          self.run();
          (self.command, self.numbers, self.count) = (byte, [0; 5], 0);
        }
        b'$' | b'-' => {
          self.run();
          self.x = 0;
          self.y += if byte == b'-' { 6 } else { 0 };
        }
        _ => {}
      }
    }
  }

  // Runs the command that waits for its last number.
  fn run(&mut self) {
    let [a, kind, x, y, z] = self.numbers;
    match std::mem::take(&mut self.command) {
      b'!' => self.repeat = a.max(1) as usize,
      b'"' => {
        self.raster = [x, y].map(|side| side.min(SIDE) as usize);
        // The right width at the start saves the moves of the rows.
        if self.stride == 0 && self.raster[0] * self.raster[1] * 4 <= LIMIT {
          self.stride = self.raster[0];
          self.pixels.reserve(self.raster[0] * (self.raster[1] + 5));
        }
      }
      b'#' => {
        let color = &mut self.colors[a as usize % COLORS];
        if self.count == 4 {
          *color = match kind {
            // The hue starts at blue.
            1 => {
              let hue = ((x % 360 + 240) % 360) as f32 / 60.;
              let [light, full] = [y, z].map(|part| part.min(100) as f32 / 100.);
              let chroma = (1. - (2. * light - 1.).abs()) * full;
              let middle = chroma * (1. - (hue % 2. - 1.).abs());
              let rgb = match hue as u32 {
                0 => [chroma, middle, 0.],
                1 => [middle, chroma, 0.],
                2 => [0., chroma, middle],
                3 => [0., middle, chroma],
                4 => [middle, 0., chroma],
                _ => [chroma, 0., middle],
              };
              let [r, g, b] = rgb.map(|part| {
                ((part + light - chroma / 2.) * 255.)
                  .round()
                  .clamp(0., 255.) as u8
              });
              [r, g, b, 255]
            }
            _ => percent([x, y, z]),
          };
        }
        self.color = *color;
      }
      _ => {}
    }
  }

  // Sets the pixels of `bits` in `count` columns.
  fn draw(&mut self, mut bits: u8, count: usize) {
    let (right, bottom) = (self.x + count, self.y + 6);
    if right > self.stride {
      let stride = right
        .max(self.stride * 2)
        .max(self.raster[0])
        .clamp(64, SIDE as usize);
      let rows = self.pixels.len().checked_div(self.stride).unwrap_or(0);
      if stride * rows.max(bottom) * 4 > LIMIT {
        return;
      }
      let mut pixels =
        Vec::with_capacity(stride * rows.max(self.raster[1] + 5).min(LIMIT / 4 / stride));
      if self.stride > 0 {
        for row in self.pixels.chunks_exact(self.stride) {
          pixels.extend_from_slice(row);
          pixels.resize(pixels.len() + stride - self.stride, [0; 4]);
        }
      }
      (self.pixels, self.stride) = (pixels, stride);
    }
    if self.pixels.len() < self.stride * bottom {
      if self.y >= SIDE as usize || self.stride * bottom * 4 > LIMIT {
        return;
      }
      self.pixels.resize(self.stride * bottom, [0; 4]);
    }
    self.end[0] = self.end[0].max(right);
    self.end[1] = self.end[1].max(bottom + 2 - bits.leading_zeros() as usize);
    let start = self.y * self.stride + self.x;
    while bits != 0 {
      let at = start + bits.trailing_zeros() as usize * self.stride;
      if count == 1 {
        self.pixels[at] = self.color;
      } else {
        self.pixels[at..at + count].fill(self.color);
      }
      bits &= bits - 1;
    }
  }

  /// The RGBA pixels and their size. `None` for an image without pixels.
  pub fn finish(mut self) -> Option<(Vec<[u8; 4]>, [u32; 2])> {
    self.run();
    if self.pixels.is_empty() {
      return None;
    }
    let mut size = [0, 1].map(|axis| self.end[axis].max(self.raster[axis]));
    if size[0] * size[1] * 4 > LIMIT {
      size = self.end;
    }
    let [width, height] = size.map(|side| side.min(SIDE as usize));
    if self.stride > width {
      for y in 1..self.pixels.len() / self.stride {
        let from = y * self.stride;
        self.pixels.copy_within(from..from + width, y * width);
      }
    } else if self.stride < width {
      let mut pixels = Vec::with_capacity(width * height);
      for row in self.pixels.chunks_exact(self.stride) {
        pixels.extend_from_slice(row);
        pixels.resize(pixels.len() + width - self.stride, [0; 4]);
      }
      self.pixels = pixels;
    }
    // The last band has rows below the image, and moved rows leave old pixels.
    let rows = self.pixels.len() / self.stride.max(width);
    self.pixels.truncate(width * rows.min(height));
    self.pixels.resize(width * height, [0; 4]);
    Some((self.pixels, [width as u32, height as u32]))
  }
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const VALUES: [u8; 256] = {
  let mut values = [255; 256];
  let mut index = 0;
  while index < 64 {
    values[DIGITS[index] as usize] = index as u8;
    index += 1;
  }
  values
};

pub fn encode(bytes: &[u8], out: &mut Vec<u8>) {
  out.reserve(bytes.len().div_ceil(3) * 4);
  for part in bytes.chunks(3) {
    let word = part
      .iter()
      .fold(0, |word, byte| word << 8 | u32::from(*byte))
      << (8 * (3 - part.len()));
    for index in 0..4 {
      out.push(if index <= part.len() {
        DIGITS[(word >> (18 - 6 * index) & 63) as usize]
      } else {
        b'='
      });
    }
  }
}

/// Decodes Base64 while it arrives. Padding ends a part, and characters that are not Base64 are skipped.
#[derive(Default)]
pub struct Base64 {
  pub bytes: Vec<u8>,
  word: u32,
  bits: u32,
}

impl Base64 {
  pub fn feed(&mut self, mut data: &[u8]) {
    self.bytes.reserve(data.len() / 4 * 3 + 3);
    while let Some((&byte, rest)) = data.split_first() {
      if self.bits == 0 {
        let parts = data.as_chunks::<4>().0;
        let mut read = 0;
        for part in parts {
          let [a, b, c, d] = part.map(|byte| VALUES[byte as usize]);
          if (a | b | c | d) & 0x80 != 0 {
            break;
          }
          let word = u32::from(a) << 18 | u32::from(b) << 12 | u32::from(c) << 6 | u32::from(d);
          self.bytes.extend_from_slice(&word.to_be_bytes()[1..]);
          read += 4;
        }
        if read > 0 {
          data = &data[read..];
          continue;
        }
      }
      data = rest;
      match VALUES[byte as usize] {
        255 if byte == b'=' => (self.word, self.bits) = (0, 0),
        255 => {}
        value => {
          self.word = self.word << 6 | u32::from(value);
          self.bits += 6;
          if self.bits >= 8 {
            self.bits -= 8;
            self.bytes.push((self.word >> self.bits) as u8);
          }
        }
      }
    }
  }
}

/// The size on the screen of an inline image of iTerm2, in pixels of the program. `arguments` are the ones of the
/// sequence, `natural` is the size of the image, `cell` and `grid` are the size of a cell and the count of cells, and
/// `scale` is the count of pixels in a CSS pixel.
pub fn fit(
  arguments: &str,
  natural: [u32; 2],
  cell: [u32; 2],
  grid: [u32; 2],
  scale: f32,
) -> [f32; 2] {
  let natural = natural.map(|side| side as f32 * scale);
  let room = [0, 1].map(|axis| (cell[axis] * grid[axis]) as f32);
  let side = |name: &str, axis: usize| {
    let text = argument(arguments, name)?;
    let (number, unit) = if let Some(number) = text.strip_suffix("px") {
      (number, scale)
    } else if let Some(number) = text.strip_suffix('%') {
      (number, room[axis] / 100.)
    } else {
      (text, cell[axis] as f32)
    };
    number
      .parse::<u32>()
      .ok()
      .filter(|number| *number > 0)
      .map(|number| number as f32 * unit)
  };
  let size = match (side("width", 0), side("height", 1)) {
    (Some(width), Some(height)) if argument(arguments, "preserveAspectRatio") == Some("0") => {
      [width, height]
    }
    (width, height) => {
      let scale = match (width, height) {
        // An image that is wider than the screen shrinks.
        (None, None) => (room[0] / natural[0]).min(1.),
        _ => (width.unwrap_or(f32::MAX) / natural[0]).min(height.unwrap_or(f32::MAX) / natural[1]),
      };
      natural.map(|side| side * scale)
    }
  };
  size.map(|side| side.clamp(1., SIDE as f32))
}

/// The value of a `name=value` in a list with semicolons.
pub fn argument<'a>(arguments: &'a str, name: &str) -> Option<&'a str> {
  arguments
    .split(';')
    .find_map(|argument| argument.strip_prefix(name)?.strip_prefix('='))
}

/// What starts at an ESC. The ranges and the lengths count from it.
#[derive(Debug, PartialEq)]
pub enum Start {
  /// Nothing for this file.
  Other,
  /// The data ends before it is known.
  More,
  /// A Sixel image with a transparent background or not, and its data after `len` bytes.
  Sixel(bool, usize),
  /// `File=` and `MultipartFile=`: their arguments start after `len` bytes.
  File(usize),
  Files(usize),
  /// `FilePart=`: its data starts after `len` bytes.
  Part(usize),
  FileEnd(usize),
  /// Kitty graphics from a file or shared memory: the control data, which ends before the path.
  Path(Range<usize>),
  /// `CSI ? numbers final`: the numbers.
  Private(Range<usize>, u8),
}

/// `paths` finds the images of Kitty graphics that come from a file.
pub fn start(data: &[u8], paths: bool) -> Start {
  let Some(&kind) = data.get(1) else {
    return Start::More;
  };
  let numbers = |from: usize| {
    let rest = &data[from.min(data.len())..];
    // No sequence of this file has more numbers.
    let end = rest
      .iter()
      .take(64)
      .position(|byte| !matches!(byte, b'0'..=b'9' | b';'));
    match end {
      Some(end) => Ok(from + end),
      None if rest.len() < 64 => Err(Start::More),
      None => Err(Start::Other),
    }
  };
  match kind {
    b'[' => match data.get(2) {
      None => Start::More,
      Some(b'?') => match numbers(3) {
        Ok(end) if matches!(data[end], b'S' | b'h' | b'l') => Start::Private(3..end, data[end]),
        Ok(_) => Start::Other,
        Err(start) => start,
      },
      _ => Start::Other,
    },
    b'P' => match numbers(2) {
      Ok(end) if data[end] == b'q' => {
        let transparent = data[2..end].split(|byte| *byte == b';').nth(1) == Some(b"1");
        Start::Sixel(transparent, end + 1)
      }
      Ok(_) => Start::Other,
      Err(start) => start,
    },
    b']' => {
      let rest = &data[2..];
      for (name, found) in [
        ("1337;File=", Start::File as fn(usize) -> Start),
        ("1337;MultipartFile=", Start::Files),
        ("1337;FilePart=", Start::Part),
        ("1337;FileEnd", Start::FileEnd),
      ] {
        if rest.starts_with(name.as_bytes()) {
          return found(2 + name.len());
        }
        if name.as_bytes().starts_with(rest) {
          return Start::More;
        }
      }
      Start::Other
    }
    b'_' if paths => match data.get(2) {
      None => Start::More,
      Some(b'G') => {
        let control = &data[3..];
        let end = control
          .iter()
          .take(1024)
          .position(|byte| matches!(byte, b';' | 0x1b | 0x18 | 0x1a));
        match end {
          Some(end)
            if control[end] == b';'
              && control[..end]
                .split(|byte| *byte == b',')
                .any(|pair| matches!(pair, b"t=f" | b"t=t" | b"t=s")) =>
          {
            Start::Path(3..3 + end)
          }
          None if control.len() < 1024 => Start::More,
          _ => Start::Other,
        }
      }
      _ => Start::Other,
    },
    _ => Start::Other,
  }
}
