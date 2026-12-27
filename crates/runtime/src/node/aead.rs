//! Streaming AES-GCM tags and ChaCha20-Poly1305 for `createCipheriv()`. ring seals only whole messages, so these
//! keep the authenticator state between `update()` calls, and the data does not stay in memory.
use anyhow::{Result, anyhow};
use chacha20::{ChaCha20, KeyIvInit, cipher::StreamCipher};
use ghash::{
  GHash,
  universal_hash::{KeyInit, UniversalHash, array::Array, consts::U16},
};
use poly1305::Poly1305;

pub(crate) enum Aead {
  // GCM encrypts with AES-CTR in JavaScript. This keeps the GHASH of the ciphertext.
  Gcm {
    mac: Mac<GHash>,
    // E(K, J0), which masks the tag.
    mask: [u8; 16],
  },
  ChaCha {
    // Its state is large on x64.
    mac: Box<Mac<Poly1305>>,
    cipher: ChaCha20,
  },
}

impl Aead {
  /// GCM with the hash key `h` = E(K, 0) and `mask` = E(K, J0).
  pub(crate) fn gcm(h: &[u8], mask: &[u8], aad: &[u8]) -> Result<Self> {
    let hash = GHash::new_from_slice(h).map_err(|_| anyhow!("Invalid GCM key"))?;
    Ok(Self::Gcm {
      mac: Mac::new(hash, aad),
      mask: mask.try_into()?,
    })
  }

  pub(crate) fn chacha(key: &[u8], iv: &[u8], aad: &[u8]) -> Result<Self> {
    let mut cipher =
      ChaCha20::new_from_slices(key, iv).map_err(|_| anyhow!("Invalid key length"))?;
    // The first block makes the Poly1305 key, and the data starts at block 1.
    let mut block = [0; 64];
    cipher.apply_keystream(&mut block);
    let poly = Poly1305::new_from_slice(&block[..32]).map_err(|_| anyhow!("Invalid key length"))?;
    Ok(Self::ChaCha {
      mac: Box::new(Mac::new(poly, aad)),
      cipher,
    })
  }

  /// Adds data. GCM takes the ciphertext and gives nothing. ChaCha20 gives the output.
  pub(crate) fn update(&mut self, data: &[u8], decrypt: bool) -> Option<Vec<u8>> {
    match self {
      Self::Gcm { mac, .. } => {
        mac.update(data);
        None
      }
      Self::ChaCha { mac, cipher } => {
        let mut output = data.to_vec();
        cipher.apply_keystream(&mut output);
        mac.update(if decrypt { data } else { &output });
        Some(output)
      }
    }
  }

  pub(crate) fn tag(self) -> [u8; 16] {
    match self {
      Self::Gcm { mac, mask } => {
        let mut lengths = [0; 16];
        lengths[..8].copy_from_slice(&(mac.aad * 8).to_be_bytes());
        lengths[8..].copy_from_slice(&(mac.data * 8).to_be_bytes());
        let mut tag: [u8; 16] = mac.finish(lengths).into();
        tag
          .iter_mut()
          .zip(mask)
          .for_each(|(byte, mask)| *byte ^= mask);
        tag
      }
      Self::ChaCha { mac, .. } => {
        let mut lengths = [0; 16];
        lengths[..8].copy_from_slice(&mac.aad.to_le_bytes());
        lengths[8..].copy_from_slice(&mac.data.to_le_bytes());
        mac.finish(lengths).into()
      }
    }
  }
}

/// A universal hash of the AAD and the data, each padded to whole blocks, as GCM and RFC 8439 use it. The data
/// comes in parts of any size.
pub(crate) struct Mac<H> {
  hash: H,
  partial: [u8; 16],
  filled: usize,
  aad: u64,
  data: u64,
}

impl<H: UniversalHash<BlockSize = U16>> Mac<H> {
  fn new(hash: H, aad: &[u8]) -> Self {
    let mut mac = Self {
      hash,
      partial: [0; 16],
      filled: 0,
      aad: aad.len() as u64,
      data: 0,
    };
    mac.hash.update_padded(aad);
    mac
  }

  fn update(&mut self, mut data: &[u8]) {
    self.data += data.len() as u64;
    if self.filled > 0 {
      let take = data.len().min(16 - self.filled);
      self.partial[self.filled..self.filled + take].copy_from_slice(&data[..take]);
      self.filled += take;
      data = &data[take..];
      if self.filled < 16 {
        return;
      }
      self.hash.update(&[self.partial.into()]);
      self.filled = 0;
    }
    let (blocks, rest) = Array::slice_as_chunks(data);
    self.hash.update(blocks);
    self.partial[..rest.len()].copy_from_slice(rest);
    self.filled = rest.len();
  }

  fn finish(mut self, lengths: [u8; 16]) -> Array<u8, U16> {
    self.hash.update_padded(&self.partial[..self.filled]);
    self.hash.update(&[lengths.into()]);
    self.hash.finalize()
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
}
