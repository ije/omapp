//! Streaming AES-GCM tags and ChaCha20-Poly1305 for `createCipheriv()`. ring seals only whole messages, so these
//! keep the authenticator state between `update()` calls, and the data does not stay in memory.
use anyhow::{Result, ensure};

pub(crate) enum Aead {
  // GCM encrypts with AES-CTR in JavaScript. This keeps the GHASH of the ciphertext.
  Gcm {
    ghash: Box<Ghash>,
    // E(K, J0), which masks the tag.
    mask: u128,
  },
  ChaCha {
    poly: Poly1305,
    key: [u32; 8],
    nonce: [u32; 3],
    counter: u32,
    stream: [u8; 64],
    used: usize,
  },
}

impl Aead {
  /// GCM with the hash key `h` = E(K, 0) and `mask` = E(K, J0).
  pub(crate) fn gcm(h: &[u8], mask: &[u8], aad: &[u8]) -> Result<Self> {
    let (Ok(h), Ok(mask)) = (<[u8; 16]>::try_from(h), <[u8; 16]>::try_from(mask)) else {
      anyhow::bail!("Invalid GCM key");
    };
    let mut ghash = Box::new(Ghash::new(u128::from_be_bytes(h)));
    ghash.update(aad);
    ghash.pad();
    ghash.aad = aad.len() as u64;
    Ok(Self::Gcm {
      ghash,
      mask: u128::from_be_bytes(mask),
    })
  }

  pub(crate) fn chacha(key: &[u8], iv: &[u8], aad: &[u8]) -> Result<Self> {
    ensure!(key.len() == 32 && iv.len() == 12, "Invalid key length");
    let word = |bytes: &[u8], at: usize| {
      u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };
    let key: [u32; 8] = std::array::from_fn(|i| word(key, 4 * i));
    let nonce: [u32; 3] = std::array::from_fn(|i| word(iv, 4 * i));
    let block = chacha_block(&key, 0, &nonce);
    let mut poly = Poly1305::new(&block[..32]);
    poly.update(aad);
    poly.pad();
    poly.aad = aad.len() as u64;
    Ok(Self::ChaCha {
      poly,
      key,
      nonce,
      counter: 1,
      stream: [0; 64],
      used: 64,
    })
  }

  /// Adds data. GCM takes the ciphertext and gives nothing. ChaCha20 gives the output.
  pub(crate) fn update(&mut self, data: &[u8], decrypt: bool) -> Option<Vec<u8>> {
    match self {
      Self::Gcm { ghash, .. } => {
        ghash.update(data);
        ghash.data += data.len() as u64;
        None
      }
      Self::ChaCha {
        poly,
        key,
        nonce,
        counter,
        stream,
        used,
      } => {
        if decrypt {
          poly.update(data);
        }
        let mut output = data.to_vec();
        let mut at = 0;
        while at < output.len() {
          if *used == 64 {
            *stream = chacha_block(key, *counter, nonce);
            *counter = counter.wrapping_add(1);
            *used = 0;
          }
          let take = (64 - *used).min(output.len() - at);
          for (byte, key) in output[at..at + take].iter_mut().zip(&stream[*used..]) {
            *byte ^= key;
          }
          *used += take;
          at += take;
        }
        if !decrypt {
          poly.update(&output);
        }
        poly.data += data.len() as u64;
        Some(output)
      }
    }
  }

  pub(crate) fn tag(self) -> [u8; 16] {
    match self {
      Self::Gcm { mut ghash, mask } => {
        ghash.pad();
        let lengths = (u128::from(ghash.aad * 8) << 64) | u128::from(ghash.data * 8);
        ghash.block(lengths);
        (ghash.y ^ mask).to_be_bytes()
      }
      Self::ChaCha { mut poly, .. } => {
        poly.pad();
        let mut lengths = [0; 16];
        lengths[..8].copy_from_slice(&poly.aad.to_le_bytes());
        lengths[8..].copy_from_slice(&poly.data.to_le_bytes());
        poly.update(&lengths);
        poly.finish()
      }
    }
  }
}

pub(crate) struct Ghash {
  // The product of H and each 4-bit value at each of the 32 positions of a block.
  table: [[u128; 16]; 32],
  y: u128,
  partial: [u8; 16],
  filled: usize,
  aad: u64,
  data: u64,
}

impl Ghash {
  fn new(h: u128) -> Self {
    // `powers[j]` is H·x^j. Bit p of a block, counted from the low end, stands for x^(127 - p).
    let mut powers = [0u128; 128];
    let mut v = h;
    for power in &mut powers {
      *power = v;
      v = (v >> 1) ^ if v & 1 == 1 { 0xe1 << 120 } else { 0 };
    }
    let mut table = [[0u128; 16]; 32];
    for (at, row) in table.iter_mut().enumerate() {
      for value in 1..16usize {
        let bit = value.trailing_zeros() as usize;
        row[value] = row[value & (value - 1)] ^ powers[127 - (4 * at + bit)];
      }
    }
    Self {
      table,
      y: 0,
      partial: [0; 16],
      filled: 0,
      aad: 0,
      data: 0,
    }
  }

  fn block(&mut self, block: u128) {
    let x = self.y ^ block;
    self.y = (0..32).fold(0, |y, at| y ^ self.table[at][(x >> (4 * at)) as usize & 15]);
  }

  fn update(&mut self, mut data: &[u8]) {
    if self.filled > 0 {
      let take = data.len().min(16 - self.filled);
      self.partial[self.filled..self.filled + take].copy_from_slice(&data[..take]);
      self.filled += take;
      data = &data[take..];
      if self.filled < 16 {
        return;
      }
      self.block(u128::from_be_bytes(self.partial));
      self.filled = 0;
    }
    let (blocks, rest) = data.as_chunks::<16>();
    for block in blocks {
      self.block(u128::from_be_bytes(*block));
    }
    self.partial[..rest.len()].copy_from_slice(rest);
    self.filled = rest.len();
  }

  fn pad(&mut self) {
    if self.filled > 0 {
      self.partial[self.filled..].fill(0);
      self.block(u128::from_be_bytes(self.partial));
      self.filled = 0;
    }
  }
}

fn chacha_block(key: &[u32; 8], counter: u32, nonce: &[u32; 3]) -> [u8; 64] {
  let mut input = [0u32; 16];
  input[..4].copy_from_slice(&[0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574]);
  input[4..12].copy_from_slice(key);
  input[12] = counter;
  input[13..].copy_from_slice(nonce);
  let mut x = input;
  let quarter = |x: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize| {
    x[a] = x[a].wrapping_add(x[b]);
    x[d] = (x[d] ^ x[a]).rotate_left(16);
    x[c] = x[c].wrapping_add(x[d]);
    x[b] = (x[b] ^ x[c]).rotate_left(12);
    x[a] = x[a].wrapping_add(x[b]);
    x[d] = (x[d] ^ x[a]).rotate_left(8);
    x[c] = x[c].wrapping_add(x[d]);
    x[b] = (x[b] ^ x[c]).rotate_left(7);
  };
  for _ in 0..10 {
    quarter(&mut x, 0, 4, 8, 12);
    quarter(&mut x, 1, 5, 9, 13);
    quarter(&mut x, 2, 6, 10, 14);
    quarter(&mut x, 3, 7, 11, 15);
    quarter(&mut x, 0, 5, 10, 15);
    quarter(&mut x, 1, 6, 11, 12);
    quarter(&mut x, 2, 7, 8, 13);
    quarter(&mut x, 3, 4, 9, 14);
  }
  let mut output = [0; 64];
  for (at, word) in x.iter().enumerate() {
    output[4 * at..4 * at + 4].copy_from_slice(&word.wrapping_add(input[at]).to_le_bytes());
  }
  output
}

// Poly1305 with 26-bit limbs, as poly1305-donna.
pub(crate) struct Poly1305 {
  r: [u32; 5],
  s: [u32; 4],
  h: [u32; 5],
  partial: [u8; 16],
  filled: usize,
  aad: u64,
  data: u64,
}

impl Poly1305 {
  fn new(key: &[u8]) -> Self {
    let word = |at: usize| u32::from_le_bytes([key[at], key[at + 1], key[at + 2], key[at + 3]]);
    Self {
      r: [
        word(0) & 0x3ff_ffff,
        (word(3) >> 2) & 0x3ff_ff03,
        (word(6) >> 4) & 0x3ff_c0ff,
        (word(9) >> 6) & 0x3f0_3fff,
        (word(12) >> 8) & 0x00f_ffff,
      ],
      s: [word(16), word(20), word(24), word(28)],
      h: [0; 5],
      partial: [0; 16],
      filled: 0,
      aad: 0,
      data: 0,
    }
  }

  fn block(&mut self, m: &[u8]) {
    let word = |at: usize| u32::from_le_bytes([m[at], m[at + 1], m[at + 2], m[at + 3]]);
    let [r0, r1, r2, r3, r4] = self.r.map(u64::from);
    let (s1, s2, s3, s4) = (r1 * 5, r2 * 5, r3 * 5, r4 * 5);
    let h = &mut self.h;
    h[0] += word(0) & 0x3ff_ffff;
    h[1] += (word(3) >> 2) & 0x3ff_ffff;
    h[2] += (word(6) >> 4) & 0x3ff_ffff;
    h[3] += (word(9) >> 6) & 0x3ff_ffff;
    h[4] += (word(12) >> 8) | (1 << 24);
    let [h0, h1, h2, h3, h4] = h.map(u64::from);
    let d = [
      h0 * r0 + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1,
      h0 * r1 + h1 * r0 + h2 * s4 + h3 * s3 + h4 * s2,
      h0 * r2 + h1 * r1 + h2 * r0 + h3 * s4 + h4 * s3,
      h0 * r3 + h1 * r2 + h2 * r1 + h3 * r0 + h4 * s4,
      h0 * r4 + h1 * r3 + h2 * r2 + h3 * r1 + h4 * r0,
    ];
    let mut carry = 0u64;
    for (limb, value) in h.iter_mut().zip(d) {
      let value = value + carry;
      *limb = (value & 0x3ff_ffff) as u32;
      carry = value >> 26;
    }
    let value = u64::from(h[0]) + carry * 5;
    h[0] = (value & 0x3ff_ffff) as u32;
    h[1] += (value >> 26) as u32;
  }

  fn update(&mut self, mut data: &[u8]) {
    if self.filled > 0 {
      let take = data.len().min(16 - self.filled);
      self.partial[self.filled..self.filled + take].copy_from_slice(&data[..take]);
      self.filled += take;
      data = &data[take..];
      if self.filled < 16 {
        return;
      }
      let partial = self.partial;
      self.block(&partial);
      self.filled = 0;
    }
    let (blocks, rest) = data.as_chunks::<16>();
    for block in blocks {
      self.block(block);
    }
    self.partial[..rest.len()].copy_from_slice(rest);
    self.filled = rest.len();
  }

  // The AEAD pads each part to whole blocks with zeros.
  fn pad(&mut self) {
    if self.filled > 0 {
      self.partial[self.filled..].fill(0);
      let partial = self.partial;
      self.block(&partial);
      self.filled = 0;
    }
  }

  fn finish(self) -> [u8; 16] {
    let mut h = self.h;
    let mut carry = 0;
    for limb in h.iter_mut().skip(1) {
      *limb += carry;
      carry = *limb >> 26;
      *limb &= 0x3ff_ffff;
    }
    h[0] += carry * 5;
    carry = h[0] >> 26;
    h[0] &= 0x3ff_ffff;
    h[1] += carry;
    // h - p, used when h >= p.
    let mut g = [0u32; 5];
    carry = 5;
    for (limb, value) in g.iter_mut().zip(h).take(4) {
      let value = value + carry;
      *limb = value & 0x3ff_ffff;
      carry = value >> 26;
    }
    g[4] = h[4].wrapping_add(carry).wrapping_sub(1 << 26);
    let keep = (g[4] >> 31).wrapping_sub(1);
    for (limb, value) in h.iter_mut().zip(g) {
      *limb = (*limb & !keep) | (value & keep);
    }
    let words = [
      h[0] | (h[1] << 26),
      (h[1] >> 6) | (h[2] << 20),
      (h[2] >> 12) | (h[3] << 14),
      (h[3] >> 18) | (h[4] << 8),
    ];
    let mut output = [0; 16];
    let mut sum = 0u64;
    for (at, (word, s)) in words.iter().zip(self.s).enumerate() {
      sum = u64::from(*word) + u64::from(s) + (sum >> 32);
      output[4 * at..4 * at + 4].copy_from_slice(&(sum as u32).to_le_bytes());
    }
    output
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn chacha20_poly1305_matches_rfc_8439() {
    // RFC 8439 2.8.2: the tag of the whole message, written in three parts.
    let key: Vec<u8> = (0x80..0xa0).collect();
    let iv = [7, 0, 0, 0, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47];
    let aad = [
      0x50, 0x51, 0x52, 0x53, 0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7,
    ];
    let text = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
    let mut sealing = Aead::chacha(&key, &iv, &aad).unwrap();
    let mut sealed = Vec::new();
    for part in [&text[..1], &text[1..70], &text[70..]] {
      sealed.extend(sealing.update(part, false).unwrap());
    }
    let hex: String = sealing
      .tag()
      .iter()
      .map(|byte| format!("{byte:02x}"))
      .collect();
    assert_eq!(hex, "1ae10b594f09e26a7e902ecbd0600691");
    assert_eq!(&sealed[..4], &[0xd3, 0x1a, 0x8d, 0x34]);
    let mut opening = Aead::chacha(&key, &iv, &aad).unwrap();
    assert_eq!(opening.update(&sealed, true).unwrap(), text);
    let hex: String = opening
      .tag()
      .iter()
      .map(|byte| format!("{byte:02x}"))
      .collect();
    assert_eq!(hex, "1ae10b594f09e26a7e902ecbd0600691");
  }

  #[test]
  fn ghash_matches_the_bitwise_product() {
    let gmul = |x: u128, y: u128| {
      let (mut z, mut v) = (0u128, y);
      for bit in (0..128).rev() {
        if x >> bit & 1 == 1 {
          z ^= v;
        }
        v = (v >> 1) ^ if v & 1 == 1 { 0xe1 << 120 } else { 0 };
      }
      z
    };
    let h = 0x66e9_4bd4_ef8a_2c3b_884c_fa59_ca34_2b2e;
    let mut ghash = Ghash::new(h);
    let mut expected = 0;
    for block in [
      1u128,
      0x8000_0000_0000_0000_0000_0000_0000_0000,
      u128::MAX,
      0x0388_dace_60b6_a392_f328_c2b9_71b2_fe78,
    ] {
      ghash.block(block);
      expected = gmul(expected ^ block, h);
      assert_eq!(ghash.y, expected);
    }
  }
}
