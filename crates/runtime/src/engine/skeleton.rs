// The skeletons of scripts that never leave memory: those of the runtime and of a built app. With its skeleton, LightJS
// runs a script in place and reads a function only when something calls it. The address of the text finds it, so the
// code between the bundle and the engine only passes text.

use std::{collections::HashMap, sync::RwLock};

pub use lightjs::skeleton as make;

type Skeletons = HashMap<usize, (usize, &'static [u8])>;
static SKELETONS: RwLock<Option<Skeletons>> = RwLock::new(None);

// `text` ends with a NUL byte, and `skeleton` is aligned to four bytes.
pub(crate) fn register(text: &'static [u8], skeleton: &'static [u8]) {
  assert!(text.last() == Some(&0) && skeleton.as_ptr().addr().is_multiple_of(4));
  (SKELETONS.write().unwrap())
    .get_or_insert_default()
    .insert(text.as_ptr() as usize, (text.len() - 1, skeleton));
}

pub(crate) fn find(text: &str) -> Option<&'static [u8]> {
  let skeletons = SKELETONS.read().unwrap();
  let &(length, skeleton) = skeletons.as_ref()?.get(&(text.as_ptr() as usize))?;
  (length == text.len()).then_some(skeleton)
}
