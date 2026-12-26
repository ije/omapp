use crate::{engine::payload::write, web::bytes};
use anyhow::{Context, Result, bail, ensure};
use ring::{
  aead, hmac,
  rand::{SecureRandom, SystemRandom},
  signature::{self, KeyPair},
};
use serde_json::{Value, json};

// Runs `$body` with `$curve` as the crate of the named curve.
macro_rules! curve {
  ($name:expr, $curve:ident => $body:expr) => {
    match $name {
      "P-256" => {
        use p256 as $curve;
        $body
      }
      "P-384" => {
        use p384 as $curve;
        $body
      }
      "P-521" => {
        use p521 as $curve;
        $body
      }
      _ => bail!("Unsupported named curve"),
    }
  };
}

// Runs `$body` with `$hash` as the digest type of a WebCrypto hash name.
macro_rules! hash {
  ($name:expr, $hash:ident => $body:expr) => {
    match $name {
      "SHA-1" => {
        type $hash = sha1::Sha1;
        $body
      }
      "SHA-256" => {
        type $hash = sha2::Sha256;
        $body
      }
      "SHA-384" => {
        type $hash = sha2::Sha384;
        $body
      }
      "SHA-512" => {
        type $hash = sha2::Sha512;
        $body
      }
      _ => bail!("Unsupported digest algorithm"),
    }
  };
}

struct Random;
impl rsa::rand_core::TryRng for Random {
  type Error = getrandom::Error;
  fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
    let mut bytes = [0; 4];
    getrandom::fill(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
  }
  fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
  }
  fn try_fill_bytes(&mut self, bytes: &mut [u8]) -> Result<(), Self::Error> {
    getrandom::fill(bytes)
  }
}
impl rsa::rand_core::TryCryptoRng for Random {}

// An RSA key from the DER of a PKCS #1 private or public key.
fn rsa_key(der_key: &[u8], private: bool) -> Result<(rsa::PublicKey, Option<rsa::PrivateKey>)> {
  let mut input = der_key;
  let mut fields = der(&mut input, 0x30)?;
  if private {
    der(&mut fields, 2)?;
  }
  let mut next = || der(&mut fields, 2).map(rsa::BoxedUint::from_be_slice_vartime);
  let (n, e) = (next()?, next()?);
  if !private {
    return Ok((
      rsa::PublicKey::new_with_size_limits(n, e, 512..=16384)?,
      None,
    ));
  }
  let (d, p, q) = (next()?, next()?, next()?);
  let key = rsa::PrivateKey::from_components(n, e, d, vec![p, q])?;
  Ok((key.to_public_key(), Some(key)))
}

fn der<'a>(input: &mut &'a [u8], tag: u8) -> Result<&'a [u8]> {
  ensure!(input.len() >= 2 && input[0] == tag, "Invalid DER key");
  let mut length = usize::from(input[1]);
  let mut offset = 2;
  if length & 128 != 0 {
    let count = length & 127;
    ensure!(
      count > 0 && count <= 4 && input.len() >= 2 + count,
      "Invalid DER length"
    );
    length = 0;
    for &byte in &input[2..2 + count] {
      length = (length << 8) | usize::from(byte);
    }
    offset += count;
  }
  ensure!(input.len() >= offset + length, "Truncated DER key");
  let value = &input[offset..offset + length];
  *input = &input[offset + length..];
  Ok(value)
}

// AES through the system library where there is one. `ctr` XORs the keystream of a full 128-bit counter from
// `counter`, starting `skip` bytes into its first block.
#[cfg(target_os = "macos")]
mod os {
  use anyhow::{Result, ensure};
  use std::ffi::c_void;
  unsafe extern "C" {
    fn CCCryptorCreateWithMode(
      op: u32,
      mode: u32,
      algorithm: u32,
      padding: u32,
      iv: *const u8,
      key: *const u8,
      key_length: usize,
      tweak: *const u8,
      tweak_length: usize,
      rounds: i32,
      options: u32,
      cryptor: *mut *mut c_void,
    ) -> i32;
    fn CCCryptorUpdate(
      cryptor: *mut c_void,
      input: *const u8,
      length: usize,
      output: *mut u8,
      available: usize,
      moved: *mut usize,
    ) -> i32;
    fn CCCryptorRelease(cryptor: *mut c_void) -> i32;
  }
  fn run(key: &[u8], iv: &[u8; 16], mode: u32, decrypt: bool, parts: [&mut [u8]; 2]) -> Result<()> {
    let mut cryptor = std::ptr::null_mut();
    // kCCAlgorithmAES, ccNoPadding, and kCCModeOptionCTR_BE for CTR.
    let status = unsafe {
      CCCryptorCreateWithMode(
        u32::from(decrypt),
        mode,
        0,
        0,
        iv.as_ptr(),
        key.as_ptr(),
        key.len(),
        std::ptr::null(),
        0,
        0,
        if mode == 4 { 2 } else { 0 },
        &mut cryptor,
      )
    };
    ensure!(status == 0, "AES failed");
    let mut status = 0;
    for part in parts {
      let mut moved = 0;
      if status == 0 && !part.is_empty() {
        status = unsafe {
          CCCryptorUpdate(
            cryptor,
            part.as_ptr(),
            part.len(),
            part.as_mut_ptr(),
            part.len(),
            &mut moved,
          )
        };
      }
    }
    unsafe { CCCryptorRelease(cryptor) };
    ensure!(status == 0, "AES failed");
    Ok(())
  }
  pub(super) fn cbc(key: &[u8], iv: &[u8; 16], decrypt: bool, data: &mut [u8]) -> Result<()> {
    run(key, iv, 2, decrypt, [data, &mut []])
  }
  pub(super) fn ctr(key: &[u8], counter: &[u8; 16], skip: usize, data: &mut [u8]) -> Result<()> {
    run(key, counter, 4, false, [&mut [0; 16][..skip], data])
  }
  pub(super) fn ecb(key: &[u8], decrypt: bool, data: &mut [u8]) -> Result<()> {
    run(key, &[0; 16], 1, decrypt, [data, &mut []])
  }
}

#[cfg(not(target_os = "macos"))]
mod os {
  #[cfg(target_os = "linux")]
  use aes::cipher::{Array, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
  use anyhow::Result;
  #[cfg(target_os = "linux")]
  fn with<T>(key: &[u8], run: impl FnOnce(&dyn Fn(&mut [u8], bool)) -> T) -> Result<T> {
    macro_rules! each {
      ($cipher:ty) => {{
        let cipher = <$cipher>::new_from_slice(key)?;
        run(&|data: &mut [u8], decrypt: bool| {
          let (blocks, _) = Array::slice_as_chunks_mut(data);
          if decrypt {
            cipher.decrypt_blocks(blocks)
          } else {
            cipher.encrypt_blocks(blocks)
          }
        })
      }};
    }
    Ok(match key.len() {
      16 => each!(aes::Aes128),
      24 => each!(aes::Aes192),
      _ => each!(aes::Aes256),
    })
  }
  #[cfg(target_os = "linux")]
  pub(super) fn cbc(key: &[u8], iv: &[u8; 16], decrypt: bool, data: &mut [u8]) -> Result<()> {
    with(key, |ecb| {
      let mut chain = *iv;
      for block in data.as_chunks_mut::<16>().0 {
        let saved = *block;
        if !decrypt {
          block
            .iter_mut()
            .zip(&chain)
            .for_each(|(byte, key)| *byte ^= key);
        }
        ecb(block, decrypt);
        if decrypt {
          block
            .iter_mut()
            .zip(&chain)
            .for_each(|(byte, key)| *byte ^= key);
          chain = saved;
        } else {
          chain = *block;
        }
      }
    })
  }

  #[cfg(windows)]
  mod bcrypt {
    use anyhow::{Result, ensure};
    use std::ffi::c_void;
    #[link(name = "bcrypt")]
    unsafe extern "system" {
      fn BCryptOpenAlgorithmProvider(
        algorithm: *mut *mut c_void,
        id: *const u16,
        implementation: *const u16,
        flags: u32,
      ) -> i32;
      fn BCryptSetProperty(
        object: *mut c_void,
        property: *const u16,
        input: *const u8,
        size: u32,
        flags: u32,
      ) -> i32;
      fn BCryptGenerateSymmetricKey(
        algorithm: *mut c_void,
        key: *mut *mut c_void,
        object: *mut u8,
        object_size: u32,
        secret: *const u8,
        secret_size: u32,
        flags: u32,
      ) -> i32;
      fn BCryptEncrypt(
        key: *mut c_void,
        input: *const u8,
        input_size: u32,
        padding: *const c_void,
        iv: *mut u8,
        iv_size: u32,
        output: *mut u8,
        output_size: u32,
        result: *mut u32,
        flags: u32,
      ) -> i32;
      fn BCryptDecrypt(
        key: *mut c_void,
        input: *const u8,
        input_size: u32,
        padding: *const c_void,
        iv: *mut u8,
        iv_size: u32,
        output: *mut u8,
        output_size: u32,
        result: *mut u32,
        flags: u32,
      ) -> i32;
      fn BCryptDestroyKey(key: *mut c_void) -> i32;
      fn BCryptCloseAlgorithmProvider(algorithm: *mut c_void, flags: u32) -> i32;
    }
    fn wide(text: &str) -> Vec<u16> {
      text.encode_utf16().chain([0]).collect()
    }
    // An AES key with the chaining mode `mode`. The provider and key are made once for all the runs of a call.
    pub(super) struct Key(*mut c_void, *mut c_void);
    impl Key {
      pub(super) fn new(key: &[u8], mode: &str) -> Result<Self> {
        let mode = wide(mode);
        let mut this = Key(std::ptr::null_mut(), std::ptr::null_mut());
        let mut status = unsafe {
          BCryptOpenAlgorithmProvider(&mut this.0, wide("AES").as_ptr(), std::ptr::null(), 0)
        };
        if status >= 0 {
          status = unsafe {
            BCryptSetProperty(
              this.0,
              wide("ChainingMode").as_ptr(),
              mode.as_ptr().cast(),
              (mode.len() * 2) as u32,
              0,
            )
          };
        }
        if status >= 0 {
          status = unsafe {
            BCryptGenerateSymmetricKey(
              this.0,
              &mut this.1,
              std::ptr::null_mut(),
              0,
              key.as_ptr(),
              key.len() as u32,
              0,
            )
          };
        }
        ensure!(status >= 0, "AES failed");
        Ok(this)
      }
      // Runs `data` through the key, with `iv` for CBC. `output` is scratch space.
      pub(super) fn run(
        &self,
        iv: Option<[u8; 16]>,
        decrypt: bool,
        data: &mut [u8],
        output: &mut Vec<u8>,
      ) -> Result<()> {
        if data.is_empty() {
          return Ok(());
        }
        let (mut iv, mut done) = (iv, 0);
        output.resize(data.len(), 0);
        let (iv_pointer, iv_size) = iv
          .as_mut()
          .map_or((std::ptr::null_mut(), 0), |iv| (iv.as_mut_ptr(), 16));
        let status = unsafe {
          (if decrypt {
            BCryptDecrypt
          } else {
            BCryptEncrypt
          })(
            self.1,
            data.as_ptr(),
            data.len() as u32,
            std::ptr::null(),
            iv_pointer,
            iv_size,
            output.as_mut_ptr(),
            data.len() as u32,
            &mut done,
            0,
          )
        };
        ensure!(status >= 0, "AES failed");
        data.copy_from_slice(&output[..data.len()]);
        Ok(())
      }
    }
    impl Drop for Key {
      fn drop(&mut self) {
        unsafe {
          if !self.1.is_null() {
            BCryptDestroyKey(self.1);
          }
          if !self.0.is_null() {
            BCryptCloseAlgorithmProvider(self.0, 0);
          }
        }
      }
    }
  }
  #[cfg(windows)]
  fn with<T>(key: &[u8], run: impl FnOnce(&dyn Fn(&mut [u8], bool)) -> T) -> Result<T> {
    let cipher = bcrypt::Key::new(key, "ChainingModeECB")?;
    let (failed, output) = (
      std::cell::Cell::new(false),
      std::cell::RefCell::new(Vec::new()),
    );
    let result = run(&|data: &mut [u8], decrypt: bool| {
      failed.set(
        failed.get()
          | cipher
            .run(None, decrypt, data, &mut output.borrow_mut())
            .is_err(),
      )
    });
    anyhow::ensure!(!failed.get(), "AES failed");
    Ok(result)
  }
  #[cfg(windows)]
  pub(super) fn cbc(key: &[u8], iv: &[u8; 16], decrypt: bool, data: &mut [u8]) -> Result<()> {
    bcrypt::Key::new(key, "ChainingModeCBC")?.run(Some(*iv), decrypt, data, &mut Vec::new())
  }

  pub(super) fn ecb(key: &[u8], decrypt: bool, data: &mut [u8]) -> Result<()> {
    with(key, |ecb| ecb(data, decrypt))
  }

  pub(super) fn ctr(key: &[u8], counter: &[u8; 16], skip: usize, data: &mut [u8]) -> Result<()> {
    with(key, |ecb| {
      let (start, mut block, mut at, mut skip) = (u128::from_be_bytes(*counter), 0u128, 0, skip);
      let mut stream = [0; 4096];
      while at < data.len() {
        for item in stream.as_chunks_mut::<16>().0 {
          *item = start.wrapping_add(block).to_be_bytes();
          block += 1;
        }
        ecb(&mut stream, false);
        let keys = &stream[skip..];
        let end = data.len().min(at + keys.len());
        data[at..end]
          .iter_mut()
          .zip(keys)
          .for_each(|(byte, key)| *byte ^= key);
        (at, skip) = (end, 0);
      }
    })
  }
}

// CBC with PKCS #7 padding when `args[5]` is set, after the bytes of `args[7]`. Or CTR from byte `args[5]`, with the
// counter in the low `args[6]` bits. Or AES-KW, which unwraps when `args[4]` is set.
fn aes(args: &Value) -> Result<Vec<u8>> {
  let key = bytes(&args[1])?;
  ensure!(matches!(key.len(), 16 | 24 | 32), "Invalid key length");
  let mut data = if args[7].is_null() {
    Vec::new()
  } else {
    bytes(&args[7])?
  };
  match crate::engine::payload::slice(&args[3]) {
    Some(input) => data.extend_from_slice(input?),
    None => data.extend(bytes(&args[3])?),
  }
  if args[0] == "kw" {
    // RFC 3394. A wrap adds the 8 bytes of the check value, and an unwrap removes them.
    let unwrap = args[4] == true;
    ensure!(
      data.len().is_multiple_of(8) && data.len() >= if unwrap { 24 } else { 16 },
      "Invalid key wrap data length"
    );
    const CHECK: [u8; 8] = [0xa6; 8];
    let mut check = if unwrap {
      data
        .drain(..8)
        .collect::<Vec<_>>()
        .try_into()
        .unwrap_or_default()
    } else {
      CHECK
    };
    let count = data.len() / 8;
    let mut block = [0; 16];
    for step in 0..6 * count {
      let step = if unwrap { 6 * count - 1 - step } else { step };
      let index = step % count;
      let turn = (step + 1) as u64;
      let item = &mut data[index * 8..index * 8 + 8];
      if unwrap {
        for (byte, mix) in check.iter_mut().zip(turn.to_be_bytes()) {
          *byte ^= mix;
        }
      }
      block[..8].copy_from_slice(&check);
      block[8..].copy_from_slice(item);
      os::ecb(&key, unwrap, &mut block)?;
      check.copy_from_slice(&block[..8]);
      item.copy_from_slice(&block[8..]);
      if !unwrap {
        for (byte, mix) in check.iter_mut().zip(turn.to_be_bytes()) {
          *byte ^= mix;
        }
      }
    }
    if unwrap {
      ensure!(check == CHECK, "The wrapped key is not valid");
      return Ok(data);
    }
    let mut wrapped = check.to_vec();
    wrapped.extend(data);
    return Ok(wrapped);
  }
  let iv: [u8; 16] = bytes(&args[2])?
    .try_into()
    .map_err(|_| anyhow::anyhow!("Invalid initialization vector"))?;
  if args[0] == "ctr" {
    let offset = args[5].as_u64().unwrap_or(0);
    let mask = u128::MAX >> (128 - args[6].as_u64().unwrap_or(128).clamp(1, 128));
    let start = u128::from_be_bytes(iv);
    let (mut block, mut skip, mut at) = (u128::from(offset / 16), (offset % 16) as usize, 0);
    // The counter wraps in its low bits, and CommonCrypto carries only in the low 64 bits, so each run up to a
    // wrap starts again from the counter at that point.
    while at < data.len() {
      let counter = start & !mask | start.wrapping_add(block) & mask;
      let room = (mask - (counter & mask))
        .min(u128::from(u64::MAX - counter as u64))
        .saturating_add(1);
      let end = usize::try_from(room.saturating_mul(16)).map_or(data.len(), |size| {
        data.len().min(at.saturating_add(size) - skip)
      });
      os::ctr(&key, &counter.to_be_bytes(), skip, &mut data[at..end])?;
      block += (skip + end - at).div_ceil(16) as u128;
      (at, skip) = (end, 0);
    }
    return Ok(data);
  }
  let (decrypt, pad) = (args[4] == true, args[5] == true);
  if pad && !decrypt {
    let count = 16 - data.len() % 16;
    data.resize(data.len() + count, count as u8);
  }
  ensure!(
    data.len().is_multiple_of(16) && !(pad && decrypt && data.is_empty()),
    "wrong final block length"
  );
  if args[0] == "ecb" {
    os::ecb(&key, decrypt, &mut data)?;
  } else {
    os::cbc(&key, &iv, decrypt, &mut data)?;
  }
  if pad && decrypt {
    let count = usize::from(data[data.len() - 1]);
    ensure!(
      (1..=16).contains(&count)
        && data[data.len() - count..]
          .iter()
          .all(|byte| usize::from(*byte) == count),
      "bad decrypt"
    );
    data.truncate(data.len() - count);
  }
  Ok(data)
}

pub(crate) fn call(op: &str, args: &Value) -> Result<Value> {
  let rng = SystemRandom::new();
  match op {
    "generate" if args[0] == "ed25519" => {
      let mut seed = [0; 32];
      if args[1].is_null() {
        rng
          .fill(&mut seed)
          .map_err(|_| anyhow::anyhow!("Key generation failed"))?;
      } else {
        seed = bytes(&args[1])?
          .try_into()
          .map_err(|_| anyhow::anyhow!("Invalid Ed25519 key"))?;
      }
      let key = signature::Ed25519KeyPair::from_seed_unchecked(&seed)
        .map_err(|_| anyhow::anyhow!("Invalid Ed25519 key"))?;
      Ok(json!({"private":write(seed.to_vec()),"public":write(key.public_key().as_ref().to_vec())}))
    }
    "generate" if args[0] == "x25519" => {
      let mut seed = [0; 32];
      if args[1].is_null() {
        getrandom::fill(&mut seed)?;
      } else {
        seed = bytes(&args[1])?
          .try_into()
          .map_err(|_| anyhow::anyhow!("Invalid X25519 key"))?;
      }
      let public = x25519_dalek::PublicKey::from(&x25519_dalek::StaticSecret::from(seed));
      Ok(json!({"private":write(seed.to_vec()),"public":write(public.as_bytes().to_vec())}))
    }
    "generate" if args[0] == "rsa" => {
      let bits = args[1].as_u64().context("Expected a modulus length")? as usize;
      let exponent = rsa::BoxedUint::from_be_slice_vartime(&bytes(&args[2])?);
      ensure!(bits >= 512, "Invalid modulus length");
      let key = rsa::PrivateKey::new_with_exp_unchecked(&mut Random, bits, exponent)?;
      use rsa::traits::{PrivateKeyParts, PublicKeyParts};
      let [p, q] = key.primes() else {
        bail!("Key generation failed");
      };
      let parts = [
        Some(key.n().as_ref().clone()),
        Some(key.e().clone()),
        Some(key.d().clone()),
        Some(p.as_ref().clone()),
        Some(q.as_ref().clone()),
        key.dp().cloned(),
        key.dq().cloned(),
        key.crt_coefficient(),
      ];
      Ok(json!(
        parts
          .into_iter()
          .map(|part| Ok(write(
            part
              .context("Key generation failed")?
              .to_be_bytes_trimmed_vartime()
              .to_vec()
          )))
          .collect::<Result<Vec<_>>>()?
      ))
    }
    // An EC key pair, or the public key of the private key in `args[1]`.
    "generate" => curve!(args[0].as_str().unwrap_or(""), c => {
      let secret = if args[1].is_null() {
        loop {
          let mut seed = vec![0; c::FieldBytes::default().len()];
          getrandom::fill(&mut seed)?;
          if let Ok(secret) = c::SecretKey::from_slice(&seed) {
            break secret;
          }
        }
      } else {
        c::SecretKey::from_slice(&bytes(&args[1])?).map_err(|_| anyhow::anyhow!("Invalid EC key"))?
      };
      Ok(json!({"private":write(secret.to_bytes().to_vec()),"public":write(secret.public_key().to_sec1_bytes().to_vec())}))
    }),
    "ecdh" => {
      let (private, public) = (bytes(&args[1])?, bytes(&args[2])?);
      let shared = if args[0] == "X25519" {
        let private: [u8; 32] = private
          .try_into()
          .map_err(|_| anyhow::anyhow!("Invalid X25519 key"))?;
        let public: [u8; 32] = public
          .try_into()
          .map_err(|_| anyhow::anyhow!("Invalid X25519 key"))?;
        let shared = x25519_dalek::StaticSecret::from(private).diffie_hellman(&public.into());
        ensure!(
          shared.was_contributory(),
          "The X25519 public key is not valid"
        );
        shared.as_bytes().to_vec()
      } else {
        curve!(args[0].as_str().unwrap_or(""), c => {
          let secret = c::SecretKey::from_slice(&private).map_err(|_| anyhow::anyhow!("Invalid EC key"))?;
          let public = c::PublicKey::from_sec1_bytes(&public).map_err(|_| anyhow::anyhow!("Invalid EC public key"))?;
          c::ecdh::diffie_hellman(secret.to_nonzero_scalar(), public.as_affine()).raw_secret_bytes().to_vec()
        })
      };
      Ok(write(shared))
    }
    // The uncompressed SEC1 form of an EC public key in any SEC1 form.
    "point" => curve!(args[0].as_str().unwrap_or(""), c => {
      let key = c::PublicKey::from_sec1_bytes(&bytes(&args[1])?).map_err(|_| anyhow::anyhow!("Invalid EC public key"))?;
      Ok(write(key.to_sec1_bytes().to_vec()))
    }),
    // RSA-OAEP with the hash in `args[3]`, or PKCS #1 v1.5 when it is null.
    "oaep" => {
      let (data, label) = (bytes(&args[2])?, bytes(&args[4])?);
      let (public, private) = rsa_key(&bytes(&args[1])?, args[0] == true)?;
      if args[3].is_null() {
        let result = match private {
          Some(key) => key.decrypt_blinded(&mut Random, rsa::Pkcs1v15Encrypt, &data),
          None => public.encrypt(&mut Random, rsa::Pkcs1v15Encrypt, &data),
        };
        return Ok(write(
          result.map_err(|_| anyhow::anyhow!("RSA PKCS #1 v1.5 failed"))?,
        ));
      }
      let result = hash!(args[3].as_str().unwrap_or(""), H => {
        let padding = rsa::Oaep::<H>::new_with_label(label);
        match private {
          Some(key) => key.decrypt_blinded(&mut Random, padding, &data),
          None => public.encrypt(&mut Random, padding, &data),
        }
      });
      Ok(write(
        result.map_err(|_| anyhow::anyhow!("RSA-OAEP failed"))?,
      ))
    }
    // `args[0]` ^ `args[1]` mod the odd `args[2]`, for Diffie-Hellman.
    "modpow" => {
      use crypto_bigint::{
        BoxedUint, NonZero, Odd, modular::BoxedMontyForm, modular::BoxedMontyParams,
      };
      // Empty numbers are 0.
      let number = |value: &Value| -> Result<BoxedUint> {
        let value = bytes(value)?;
        Ok(BoxedUint::from_be_slice_vartime(if value.is_empty() {
          &[0]
        } else {
          &value
        }))
      };
      let modulus = number(&args[2])?;
      let params = BoxedMontyParams::new_vartime(
        Odd::new(modulus.clone())
          .into_option()
          .context("The modulus is even")?,
      );
      let base = number(&args[0])?.rem_vartime(
        &NonZero::new(modulus)
          .into_option()
          .context("The modulus is zero")?,
      );
      let result = BoxedMontyForm::new(base, &params)
        .pow(&number(&args[1])?)
        .retrieve();
      Ok(write(result.to_be_bytes_trimmed_vartime().to_vec()))
    }
    // A random prime of `args[0]` bits, safe when `args[1]` is set, or whether the number in `args[0]` is prime.
    "prime" => {
      let flavor = if args[1] == true {
        crypto_primes::Flavor::Safe
      } else {
        crypto_primes::Flavor::Any
      };
      // As in OpenSSL, the two top bits are set.
      if let Some(bits) = args[0].as_u64() {
        let factory =
          crypto_primes::hazmat::SmallFactorsSieveFactory::<crypto_bigint::BoxedUint>::new(
            flavor,
            u32::try_from(bits)?,
            crypto_primes::hazmat::SetBits::TwoMsb,
          )
          .map_err(|error| anyhow::anyhow!("{error}"))?;
        let prime = crypto_primes::sieve_and_find(
          &mut rsa::rand_core::UnwrapErr(Random),
          factory,
          |_, candidate| crypto_primes::is_prime(flavor, candidate),
        )
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .context("No prime of this size")?;
        return Ok(write(prime.to_be_bytes_trimmed_vartime().to_vec()));
      }
      let candidate = bytes(&args[0])?;
      Ok(json!(
        !candidate.is_empty()
          && crypto_primes::is_prime(
            flavor,
            &crypto_bigint::BoxedUint::from_be_slice_vartime(&candidate)
          )
      ))
    }
    // CFB, CFB8 and OFB with AES blocks. The state is the 16-byte register and the 16-byte keystream block, and
    // `args[3]` is the offset in the block. Returns the output and then the new state.
    "aes.stream" => {
      let key = bytes(&args[1])?;
      let mut state: [u8; 32] = bytes(&args[2])?
        .try_into()
        .map_err(|_| anyhow::anyhow!("Invalid cipher state"))?;
      let (mode, decrypt) = (args[0].as_str().unwrap_or(""), args[5] == true);
      let mut at = args[3].as_u64().unwrap_or(0) as usize % 16;
      let mut data = bytes(&args[4])?;
      for byte in &mut data {
        let (register, stream) = state.split_at_mut(16);
        let input = *byte;
        if mode == "cfb8" || at == 0 {
          stream.copy_from_slice(register);
          os::ecb(&key, false, stream)?;
        }
        *byte ^= stream[if mode == "cfb8" { 0 } else { at }];
        let cipher = if decrypt { input } else { *byte };
        match mode {
          "cfb8" => {
            register.rotate_left(1);
            register[15] = cipher;
          }
          "cfb" => register[at] = cipher,
          _ if at == 0 => register.copy_from_slice(stream),
          _ => {}
        }
        at = (at + 1) % 16;
      }
      data.extend_from_slice(&state);
      Ok(write(data))
    }
    // The raw RSA operation on a number of the modulus size: with the private key when `args[0]` is true.
    "rsa" => {
      use rsa::traits::PublicKeyParts;
      let (public, private) = rsa_key(&bytes(&args[1])?, args[0] == true)?;
      let n = public.n();
      let size = n.as_ref().bit_width_vartime().div_ceil(8) as usize;
      let input = rsa::BoxedUint::from_be_slice(&bytes(&args[2])?, n.as_ref().bits_precision())?;
      ensure!(input < *n.as_ref(), "data too large for modulus");
      let result = match private {
        Some(key) => rsa::hazmat::rsa_decrypt_and_check(&key, Some(&mut Random), &input)?,
        None => rsa::hazmat::rsa_encrypt(&public, &input)?,
      };
      let mut out = result.to_be_bytes().to_vec();
      out.drain(..out.len() - size);
      Ok(write(out))
    }
    "sign" | "verify" => {
      let algorithm = args[0].as_str().context("Expected algorithm")?;
      let secret = bytes(&args[1])?;
      let public = bytes(&args[2])?;
      let data = bytes(&args[3])?;
      let signature = bytes(&args[4])?;
      let hash = args[5].as_str().unwrap_or("SHA-256");
      let p384 = public.len() == 97;
      if algorithm == "ECDSA" {
        use p256::ecdsa::signature::hazmat::{PrehashSigner, PrehashVerifier};
        // "none": Node.js gives the digest of the data.
        let digest = if hash == "none" {
          data.clone()
        } else {
          hash!(hash, H => { use sha2::Digest; H::digest(&data).to_vec() })
        };
        // Node.js gives no curve: the key length tells it.
        let named = match (op, secret.len(), public.len()) {
          ("sign", 32, _) | ("verify", _, 65) => "P-256",
          ("sign", 48, _) | ("verify", _, 97) => "P-384",
          _ => "P-521",
        };
        return curve!(args[6].as_str().unwrap_or(named), c => {
          if op == "verify" {
            let key = c::ecdsa::VerifyingKey::from_sec1_bytes(&public).map_err(|_| anyhow::anyhow!("Invalid ECDSA key"))?;
            Ok(json!(c::ecdsa::Signature::from_slice(&signature).is_ok_and(|signature| key.verify_prehash(&digest, &signature).is_ok())))
          } else {
            let key = c::ecdsa::SigningKey::from_slice(&secret).map_err(|_| anyhow::anyhow!("Invalid ECDSA key"))?;
            let signature: c::ecdsa::Signature = key.sign_prehash(&digest).map_err(|_| anyhow::anyhow!("Signing failed"))?;
            Ok(write(signature.to_bytes().to_vec()))
          }
        });
      }
      if algorithm == "rsa-pss" {
        let (key, private) = rsa_key(if op == "verify" { &public } else { &secret }, op == "sign")?;
        return hash!(hash, H => {
          use sha2::Digest;
          let digest = H::digest(&data);
          // Node.js gives no salt length: it is the digest length.
          let salt = args[6].as_u64().map_or(digest.len(), |salt| salt as usize);
          let mut padding = rsa::Pss::<H>::new_with_salt(salt);
          // Node.js verifies with any salt length for `RSA_PSS_SALTLEN_AUTO`.
          if args[6] == "auto" {
            padding.salt_len = None;
          }
          match private {
            Some(private) => Ok(write(private.sign_with_rng(&mut Random, padding, &digest).map_err(|_| anyhow::anyhow!("Signing failed"))?)),
            None => Ok(json!(key.verify(padding, &digest, &signature).is_ok())),
          }
        });
      }
      // ring takes no SHA-1 and no key under 2048 bits for PKCS #1 v1.5 signatures, and none under 2048 bits for
      // SHA-384 checks. Chrome takes them.
      let ring_key = (algorithm == "rsa" && op == "sign" && hash != "SHA-1")
        .then(|| signature::RsaKeyPair::from_der(&secret).ok())
        .flatten();
      if algorithm == "rsa" && ring_key.is_none() {
        let (key, private) = rsa_key(if op == "verify" { &public } else { &secret }, op == "sign")?;
        return hash!(hash, H => {
          use sha2::Digest;
          let (digest, padding) = (H::digest(&data), rsa::Pkcs1v15Sign::new::<H>());
          match private {
            Some(private) => Ok(write(private.sign_with_rng(&mut Random, padding, &digest).map_err(|_| anyhow::anyhow!("Signing failed"))?)),
            None => Ok(json!(key.verify(padding, &digest, &signature).is_ok())),
          }
        });
      }
      if op == "verify" && algorithm != "HMAC" {
        let verification: &'static dyn signature::VerificationAlgorithm =
          match (algorithm, hash, p384) {
            ("ECDSA", "SHA-256", false) => &signature::ECDSA_P256_SHA256_FIXED,
            ("ECDSA", "SHA-384", true) => &signature::ECDSA_P384_SHA384_FIXED,
            ("ec", "SHA-256", false) => &signature::ECDSA_P256_SHA256_ASN1,
            ("ec", "SHA-384", false) => &signature::ECDSA_P256_SHA384_ASN1,
            ("ec", "SHA-256", true) => &signature::ECDSA_P384_SHA256_ASN1,
            ("ec", "SHA-384", true) => &signature::ECDSA_P384_SHA384_ASN1,
            ("ed25519", ..) => &signature::ED25519,
            ("rsa-pss", "SHA-256", _) => &signature::RSA_PSS_2048_8192_SHA256,
            ("rsa-pss", "SHA-384", _) => &signature::RSA_PSS_2048_8192_SHA384,
            ("rsa-pss", "SHA-512", _) => &signature::RSA_PSS_2048_8192_SHA512,
            _ => bail!("Unsupported signature algorithm: {algorithm} with {hash}"),
          };
        return Ok(json!(
          signature::UnparsedPublicKey::new(verification, public)
            .verify(&data, &signature)
            .is_ok()
        ));
      }
      let failed = |_| anyhow::anyhow!("Signing failed");
      match algorithm {
        "ECDSA" | "ec" => {
          let signing = match (algorithm, hash, p384) {
            ("ECDSA", "SHA-256", false) => &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            ("ECDSA", "SHA-384", true) => &signature::ECDSA_P384_SHA384_FIXED_SIGNING,
            ("ec", "SHA-256", false) => &signature::ECDSA_P256_SHA256_ASN1_SIGNING,
            ("ec", "SHA-384", true) => &signature::ECDSA_P384_SHA384_ASN1_SIGNING,
            _ => {
              bail!("ECDSA signs P-256 keys with SHA-256 and P-384 keys with SHA-384")
            }
          };
          let key = signature::EcdsaKeyPair::from_private_key_and_public_key(
            signing, &secret, &public, &rng,
          )
          .map_err(|_| anyhow::anyhow!("Invalid ECDSA key"))?;
          return Ok(write(
            key.sign(&rng, &data).map_err(failed)?.as_ref().to_vec(),
          ));
        }
        "ed25519" => {
          let key = signature::Ed25519KeyPair::from_seed_and_public_key(&secret, &public)
            .map_err(|_| anyhow::anyhow!("Invalid Ed25519 key"))?;
          return Ok(write(key.sign(&data).as_ref().to_vec()));
        }
        "rsa" => {
          let padding: &'static dyn signature::RsaEncoding = match hash {
            "SHA-256" => &signature::RSA_PKCS1_SHA256,
            "SHA-384" => &signature::RSA_PKCS1_SHA384,
            "SHA-512" => &signature::RSA_PKCS1_SHA512,
            _ => bail!("Unsupported digest algorithm"),
          };
          let key = ring_key.context("Invalid RSA key")?;
          let mut output = vec![0; key.public().modulus_len()];
          key
            .sign(padding, &rng, &data, &mut output)
            .map_err(failed)?;
          return Ok(write(output));
        }
        _ => {}
      }
      ensure!(algorithm == "HMAC", "Unsupported signature algorithm");
      let hash = match hash {
        "SHA-1" => hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
        "SHA-256" => hmac::HMAC_SHA256,
        "SHA-384" => hmac::HMAC_SHA384,
        "SHA-512" => hmac::HMAC_SHA512,
        _ => bail!("Unsupported HMAC digest"),
      };
      let key = hmac::Key::new(hash, &secret);
      if op == "verify" {
        Ok(json!(hmac::verify(&key, &data, &signature).is_ok()))
      } else {
        Ok(write(hmac::sign(&key, &data).as_ref().to_vec()))
      }
    }
    "encrypt" | "decrypt" => {
      let key = bytes(&args[0])?;
      let iv = bytes(&args[1])?;
      let aad = bytes(&args[2])?;
      let mut data = bytes(&args[3])?;
      // Require a 16-byte tag. ring reads the last 16 bytes, so a shorter tag could authenticate a
      // truncated message.
      if op == "decrypt" && !args[4].is_null() {
        let tag = bytes(&args[4])?;
        ensure!(
          tag.len() == 16,
          "Invalid authentication tag length: {}",
          tag.len()
        );
        data.extend_from_slice(&tag);
      }
      let tag_length = args[6].as_u64().unwrap_or(16) as usize;
      if args[5].is_null() && (key.len() == 24 || iv.len() != 12 || tag_length != 16) {
        // GCM of SP 800-38D for what ring does not take: AES-192, an IV that is not 12 bytes, a short tag.
        ensure!(matches!(key.len(), 16 | 24 | 32), "Invalid key length");
        ensure!(!iv.is_empty(), "The IV is empty");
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
        let mut h = [0; 16];
        os::ecb(&key, false, &mut h)?;
        let h = u128::from_be_bytes(h);
        let ghash = |parts: [&[u8]; 2]| {
          let mut y = 0;
          for part in parts {
            for block in part.chunks(16) {
              let mut padded = [0; 16];
              padded[..block.len()].copy_from_slice(block);
              y = gmul(y ^ u128::from_be_bytes(padded), h);
            }
          }
          gmul(
            y ^ (((parts[0].len() as u128 * 8) << 64) | (parts[1].len() as u128 * 8)),
            h,
          )
        };
        let start = if iv.len() == 12 {
          u128::from_be_bytes(
            [&iv[..], &[0, 0, 0, 1]]
              .concat()
              .try_into()
              .unwrap_or_default(),
          )
        } else {
          ghash([&[], &iv])
        };
        let tag = if op == "decrypt" {
          ensure!(data.len() >= tag_length, "Authentication failed");
          data.split_off(data.len() - tag_length)
        } else {
          Vec::new()
        };
        let mut stream: Vec<u8> = (1..=data.len().div_ceil(16) as u32)
          .flat_map(|block| {
            (start & !0xffff_ffff | u128::from((start as u32).wrapping_add(block))).to_be_bytes()
          })
          .collect();
        os::ecb(&key, false, &mut stream)?;
        let cipher = |data: &mut Vec<u8>| {
          data
            .iter_mut()
            .zip(&stream)
            .for_each(|(byte, key)| *byte ^= key)
        };
        if op == "encrypt" {
          cipher(&mut data);
        }
        let mut mask = start.to_be_bytes();
        os::ecb(&key, false, &mut mask)?;
        let expected = (u128::from_be_bytes(mask) ^ ghash([&aad, &data])).to_be_bytes();
        if op == "encrypt" {
          data.extend_from_slice(&expected[..tag_length]);
        } else {
          ensure!(
            tag
              .iter()
              .zip(&expected)
              .fold(0, |diff, (a, b)| diff | (a ^ b))
              == 0,
            "Authentication failed"
          );
          cipher(&mut data);
        }
        return Ok(write(data));
      }
      let algorithm = match (args[5].as_str(), key.len()) {
        (Some("chacha20-poly1305"), 32) => &aead::CHACHA20_POLY1305,
        (None, 16) => &aead::AES_128_GCM,
        (None, 32) => &aead::AES_256_GCM,
        _ => bail!("Invalid key length"),
      };
      let key = aead::LessSafeKey::new(
        aead::UnboundKey::new(algorithm, &key).map_err(|_| anyhow::anyhow!("Invalid AES key"))?,
      );
      let nonce = aead::Nonce::try_assume_unique_for_key(&iv)
        .map_err(|_| anyhow::anyhow!("The IV must be 12 bytes"))?;
      let aad = aead::Aad::from(aad);
      if op == "encrypt" {
        key
          .seal_in_place_append_tag(nonce, aad, &mut data)
          .map_err(|_| anyhow::anyhow!("Encryption failed"))?;
      } else {
        let size = key
          .open_in_place(nonce, aad, &mut data)
          .map_err(|_| anyhow::anyhow!("Authentication failed"))?
          .len();
        data.truncate(size);
      }
      Ok(write(data))
    }
    "aes" => Ok(write(aes(args)?)),
    "pbkdf2" | "hkdf" => crate::node::system::call(op, args),
    _ => bail!("Unsupported crypto operation: {op}"),
  }
}
