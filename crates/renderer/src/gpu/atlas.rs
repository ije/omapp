use crate::{
  Rect, Size,
  text::{GlyphRaster, Raster},
};
use anyhow::{Context, Result};
use rustc_hash::{FxHashMap, FxHashSet};
use std::{
  borrow::Cow,
  cell::{Cell, RefCell},
  collections::VecDeque,
  mem,
};

const MAX_GLYPH_PIXELS: usize = 4 << 20;
const MAX_IMAGE_PIXELS: usize = 32 << 20;
const MAX_AGE: u32 = 60;
const PENDING_SUBMISSION: u64 = u64::MAX;
const MIN_TEXTURE_SIDE: i32 = 1024;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum TileKey {
  Glyph(GlyphRaster),
  Image(u64),
}

impl TileKey {
  fn kind(&self) -> PageKind {
    match self {
      Self::Glyph(params) if !params.emoji => PageKind::Mask,
      _ => PageKind::Color,
    }
  }
}

#[derive(Clone, Copy)]
pub(crate) enum PageKind {
  Mask,
  Color,
}

#[derive(Clone, Copy)]
pub(crate) struct Tile {
  pub page: u32,
  pub kind: PageKind,
  pub id: u32,
  pub rect: Rect<i32>,
}

pub(crate) trait PageStore {
  fn insert(
    &mut self,
    kind: PageKind,
    size: Size<i32>,
    bytes: &[u8],
  ) -> Result<(usize, Rect<i32>, u32)>;
  #[cfg(target_os = "linux")]
  fn insert_surface(
    &mut self,
    size: Size<i32>,
    surface: &std::sync::Arc<dyn crate::Surface>,
  ) -> Result<(usize, Rect<i32>, u32)>;
  // Queue-ordered texture writes can reuse space after submission. CPU writes must wait for completion.
  fn submissions(&self) -> (u64, u64) {
    (0, 0)
  }
  // Writes `bytes`, rows of `row` bytes, to `rect` of the page of `tile`.
  fn write(&mut self, tile: Tile, rect: Rect<i32>, bytes: &[u8], row: usize);
  // Writes run in queue order with draws, so a tile that the last frame read can take new pixels at once.
  fn ordered(&self) -> bool {
    true
  }
  fn remove(&mut self, tile: Tile);
  fn max_side(&self) -> i32;
  // Drops the spare empty pages.
  fn trim(&mut self);
}

struct Entry {
  tile: Option<Tile>,
  bounds: Rect<i32>,
  used: Cell<u32>,
  // The tile has the only copy of the pixels, so it stays until the image is removed.
  held: Cell<bool>,
}

// The texels of a tile: (color page, page, texels).
pub(crate) type Texels = (bool, u32, Rect<i32>);

// The places of freed tiles on each page, with the frame of their free.
type Freed = FxHashMap<(bool, u32), Vec<(Rect<i32>, u32)>>;

// A page keeps at most this many freed places. More join the last one.
const MAX_FREED: usize = 256;

// The tiles of old frames of a stream: the submission after which each can take new pixels, and the area that
// changed since its frame, `None` for all of it.
#[derive(Default)]
struct Spares {
  frame: u64,
  used: u32,
  tiles: Vec<(u64, Tile, Option<Rect<i32>>)>,
}

const MAX_SPARES: usize = 3;

pub(crate) struct Atlas<B> {
  tiles: RefCell<FxHashMap<TileKey, Entry>>,
  retired: RefCell<VecDeque<(u64, Tile)>>,
  frame: Cell<u32>,
  glyph_pixels: Cell<usize>,
  swept: Cell<u32>,
  pub(crate) pages: RefCell<B>,
  // The freed areas, and the new tiles there since `take_fresh`. `None` when all pages changed.
  freed: RefCell<Freed>,
  fresh: RefCell<Option<Vec<Texels>>>,
  // Tiles that a copy of the last paint can read were freed.
  evicted: Cell<bool>,
  // Tiles removed since the last paint: (color page, page, texels).
  removed: RefCell<Vec<Texels>>,
  streams: RefCell<FxHashMap<u64, Spares>>,
}

pub(crate) type Build<'a> = dyn FnMut() -> Result<Option<Raster<Cow<'a, [u8]>>>> + 'a;

fn pixels(tile: &Tile) -> usize {
  tile.rect.size.width as usize * tile.rect.size.height as usize
}

impl<B: PageStore> Atlas<B> {
  pub fn new(pages: B) -> Self {
    Self {
      tiles: RefCell::default(),
      retired: RefCell::default(),
      frame: Cell::new(0),
      glyph_pixels: Cell::new(0),
      swept: Cell::new(0),
      pages: RefCell::new(pages),
      freed: RefCell::default(),
      fresh: RefCell::new(Some(Vec::new())),
      evicted: Cell::new(false),
      removed: RefCell::default(),
      streams: RefCell::default(),
    }
  }

  pub(crate) fn evicted(&self) -> bool {
    self.evicted.get()
  }

  // The tiles removed since the last call. Canvases and videos remove one each frame, so only the copies
  // that read them paint again. Many removals stop all copies. Returns true when tiles that copies read were
  // freed.
  // `into` gets the list, and the atlas keeps the cleared buffer of `into` for later removals.
  pub(crate) fn take_removed(&self, into: &mut Vec<Texels>) -> bool {
    into.clear();
    mem::swap(into, &mut self.removed.borrow_mut());
    if into.len() > 64 {
      self.evicted.set(true);
      into.clear();
    }
    self.evicted.replace(false)
  }

  // Instances that read new pixels in the place of old ones look the same, so they must draw again.
  pub fn take_fresh(&self) -> Option<Vec<Texels>> {
    self.fresh.replace(Some(Vec::new()))
  }

  fn free(&self, pages: &mut B, tile: Tile) {
    let key = (matches!(tile.kind, PageKind::Color), tile.page);
    let mut freed = self.freed.borrow_mut();
    let places = freed.entry(key).or_default();
    let frame = self.frame.get();
    let full = places.len() >= MAX_FREED;
    match places.last_mut().filter(|_| full) {
      Some((area, at)) => (*area, *at) = (area.union(tile.rect), frame),
      None => places.push((tile.rect, frame)),
    }
    pages.remove(tile);
  }

  // Notes a new tile at the place of a freed one.
  fn refresh(&self, tile: Tile) {
    let key = (matches!(tile.kind, PageKind::Color), tile.page);
    if (self.freed.borrow().get(&key))
      .is_some_and(|places| places.iter().any(|(area, _)| area.intersects(tile.rect)))
      && let Some(fresh) = self.fresh.borrow_mut().as_mut()
    {
      fresh.push((key.0, key.1, tile.rect));
    }
  }

  // Does nothing when the image has a tile or the GPU can't read the surface.
  #[cfg(target_os = "linux")]
  pub fn insert_surface(&self, image: &crate::RenderImage) {
    let (key, size) = (TileKey::Image(image.id), image.size());
    let Some(surface) = image.surface() else {
      return;
    };
    if !crate::supports_surfaces() || self.tiles.borrow().contains_key(&key) {
      return;
    }
    let max = self.pages.borrow().max_side();
    if size.width <= 0 || size.height <= 0 || size.width > max || size.height > max {
      return;
    }
    let Ok((page, rect, id)) = self.pages.borrow_mut().insert_surface(size, surface) else {
      return;
    };
    let tile = Tile {
      page: page as u32,
      kind: PageKind::Color,
      id,
      rect,
    };
    self.refresh(tile);
    let entry = Entry {
      tile: Some(tile),
      bounds: Rect::new(Default::default(), size),
      used: Cell::new(self.frame.get()),
      held: Cell::new(false),
    };
    self.tiles.borrow_mut().insert(key, entry);
  }

  // A frame of a stream takes the tile of an old frame when one is free, and uploads only the area that changed
  // since that frame.
  pub fn insert_image(&self, image: &crate::RenderImage) -> Option<Tile> {
    let key = TileKey::Image(image.id);
    if let Some(entry) = self.tiles.borrow().get(&key) {
      entry.used.set(self.frame.get());
      return entry.tile;
    }
    let size = image.size();
    if image.is_dropped() {
      return None;
    }
    if let Some(stream) = image.stream() {
      let mut streams = self.streams.borrow_mut();
      let spares = streams.entry(stream.id).or_default();
      let [left, top, right, bottom] = stream.changed.map(|side| side as i32);
      let changed = Rect::new(
        crate::point(left, top),
        Size::new(right - left, bottom - top),
      );
      let gap = spares.frame.wrapping_add(1) != stream.frame;
      for (_, _, dirty) in &mut spares.tiles {
        *dirty = match dirty {
          Some(dirty) if !gap => Some(match (dirty.is_empty(), changed.is_empty()) {
            (true, _) => changed,
            (_, true) => *dirty,
            _ => dirty.union(changed),
          }),
          _ => None,
        };
      }
      (spares.frame, spares.used) = (stream.frame, self.frame.get());
      let mut pages = self.pages.borrow_mut();
      let (_, complete) = pages.submissions();
      let ordered = pages.ordered();
      let free = spares
        .tiles
        .iter()
        .position(|(serial, tile, _)| tile.rect.size == size && (*serial <= complete || ordered));
      if let Some(index) = free {
        let (_, tile, dirty) = spares.tiles.swap_remove(index);
        let whole = Rect::new(Default::default(), size);
        let dirty = dirty.map_or(whole, |dirty| dirty.intersect(whole));
        let bytes = image.bytes();
        if !dirty.is_empty() && bytes.len() == size.width as usize * size.height as usize * 4 {
          let row = size.width as usize * 4;
          let at = dirty.origin.y as usize * row + dirty.origin.x as usize * 4;
          let end = (dirty.bottom() - 1) as usize * row + dirty.right() as usize * 4;
          let rect = Rect::new(tile.rect.origin + dirty.origin, dirty.size);
          pages.write(tile, rect, &bytes[at..end], row);
          crate::perf::add(
            crate::perf::Count::Uploaded,
            dirty.size.width as u64 * dirty.size.height as u64 * 4,
          );
          if let Some(fresh) = self.fresh.borrow_mut().as_mut() {
            fresh.push((true, tile.page, tile.rect));
          }
        }
        let entry = Entry {
          tile: Some(tile),
          bounds: whole,
          used: Cell::new(self.frame.get()),
          held: Cell::new(false),
        };
        self.tiles.borrow_mut().insert(key, entry);
        return Some(tile);
      }
    }
    self
      .get_or_insert_with(&key, &mut || {
        let bytes = image.atlas_bytes();
        let mut upload = size;
        let plane = size.width as usize * size.height as usize * 4;
        if bytes.len() >= plane * 2
          && size.height <= self.pages.borrow().max_side() / 2
          && image.stream().is_none()
        {
          upload.height *=
            if bytes.len() == plane * 3 && size.height <= self.pages.borrow().max_side() / 3 {
              3
            } else {
              2
            };
        }
        Ok(Some((
          Rect::new(Default::default(), size),
          upload,
          Cow::Borrowed(bytes),
        )))
      })
      .map(|(tile, _)| tile)
  }

  pub fn has_image(&self, image: &crate::RenderImage) -> bool {
    (self.tiles.borrow().get(&TileKey::Image(image.id))).is_some_and(|entry| entry.tile.is_some())
  }

  // Keeps the tile of the image until it is removed. False when it has none.
  pub fn hold_image(&self, image: &crate::RenderImage) -> bool {
    let tiles = self.tiles.borrow();
    let entry = tiles
      .get(&TileKey::Image(image.id))
      .filter(|entry| entry.tile.is_some());
    entry.inspect(|entry| entry.held.set(true)).is_some()
  }

  // The tile of a stream frame stays for a later frame of the stream.
  pub fn remove_image(&self, image: &crate::RenderImage) {
    let key = TileKey::Image(image.id);
    let stream = image
      .stream()
      .filter(|_| self.tiles.borrow().contains_key(&key));
    let Some(stream) = stream else {
      return self.remove(&key);
    };
    let Some(Entry {
      tile: Some(tile), ..
    }) = self.tiles.borrow_mut().remove(&key)
    else {
      return;
    };
    (self.removed.borrow_mut()).push((true, tile.page, tile.rect));
    let mut streams = self.streams.borrow_mut();
    let spares = streams.entry(stream.id).or_default();
    let empty = Some(Rect::default());
    // The tile holds this frame, so later frames change it from there.
    let dirty = if spares.frame == stream.frame {
      empty
    } else {
      None
    };
    spares.used = self.frame.get();
    spares.tiles.push((PENDING_SUBMISSION, tile, dirty));
    if spares.tiles.len() > MAX_SPARES {
      let (_, tile, _) = spares.tiles.remove(0);
      self
        .retired
        .borrow_mut()
        .push_back((PENDING_SUBMISSION, tile));
    }
  }

  // Frees the spare tiles of streams with no frame since `age` frames.
  fn drop_spares(&self, age: u32) {
    let frame = self.frame.get();
    let mut retired = self.retired.borrow_mut();
    self.streams.borrow_mut().retain(|_, spares| {
      let keep = frame.wrapping_sub(spares.used) < age;
      if !keep {
        retired.extend(
          spares
            .tiles
            .drain(..)
            .map(|(_, tile, _)| (PENDING_SUBMISSION, tile)),
        );
      }
      keep
    });
  }

  pub fn get_or_insert_with(
    &self,
    key: &TileKey,
    build: &mut Build<'_>,
  ) -> Option<(Tile, Rect<i32>)> {
    if let Some(entry) = self.tiles.borrow().get(key) {
      entry.used.set(self.frame.get());
      return entry.tile.map(|tile| (tile, entry.bounds));
    }
    // Cache failed or oversized tiles as empty to prevent allocation retries every frame.
    let (tile, bounds) = match build() {
      Ok(Some((bounds, size, bytes))) => {
        let (max, kind) = (self.pages.borrow().max_side(), key.kind());
        let pixel = match kind {
          PageKind::Mask => 1,
          PageKind::Color => 4,
        };
        let tile = (size.width > 0 && size.height > 0 && size.width <= max && size.height <= max)
          .then(|| bytes.get(..size.width as usize * pixel * size.height as usize))
          .flatten()
          .and_then(|bytes| {
            crate::perf::add(crate::perf::Count::Uploaded, bytes.len() as u64);
            self.pages.borrow_mut().insert(kind, size, bytes).ok()
          })
          .map(|(page, rect, id)| Tile {
            page: page as u32,
            kind,
            id,
            rect,
          });
        if let Some(tile) = tile {
          self.refresh(tile);
        }
        if let (Some(tile), TileKey::Glyph(_)) = (tile, key) {
          self
            .glyph_pixels
            .set(self.glyph_pixels.get() + pixels(&tile));
        }
        (tile, bounds)
      }
      _ => (None, Rect::default()),
    };
    self.tiles.borrow_mut().insert(
      key.clone(),
      Entry {
        tile,
        bounds,
        used: Cell::new(self.frame.get()),
        held: Cell::new(false),
      },
    );
    tile.map(|tile| (tile, bounds))
  }

  fn remove(&self, key: &TileKey) {
    if let Some(Entry {
      tile: Some(tile), ..
    }) = self.tiles.borrow_mut().remove(key)
    {
      self
        .retired
        .borrow_mut()
        .push_back((PENDING_SUBMISSION, tile));
      (self.removed.borrow_mut()).push((
        matches!(tile.kind, PageKind::Color),
        tile.page,
        tile.rect,
      ));
    }
  }

  // `read` holds the tiles that the scene of this frame reads, which the next paint copies spans from.
  pub fn finish_frame(&self, read: impl IntoIterator<Item = (bool, u32, Rect<f32>)> + Clone) {
    let frame = self.frame.replace(self.frame.get().wrapping_add(1));
    if !self.streams.borrow().is_empty() {
      self.drop_spares(MAX_AGE);
    }
    self.free_retired();
    // Freed places matter while the window or cached layers can still show their old pixels.
    let mut freed = self.freed.borrow_mut();
    if !freed.is_empty() {
      let now = self.frame.get();
      freed.retain(|_, places| {
        places.retain(|(_, at)| now.wrapping_sub(*at) < MAX_AGE);
        !places.is_empty()
      });
    }
    drop(freed);
    // Images that no frame drew for a while go when they fill the budget, also while frames run without a pause.
    if frame.is_multiple_of(MAX_AGE / 4) {
      let image_pixels: usize = (self.tiles.borrow().iter())
        .filter(|(key, _)| matches!(key, TileKey::Image(_)))
        .filter_map(|(_, entry)| entry.tile.as_ref().map(pixels))
        .sum();
      if image_pixels > MAX_IMAGE_PIXELS {
        self.release_images(read.clone(), MAX_AGE);
      }
    }
    let mut glyph_pixels = self.glyph_pixels.get();
    // A sweep that frees too little, as when the scene reads most glyphs, isn't repeated at once.
    if glyph_pixels <= MAX_GLYPH_PIXELS || frame.wrapping_sub(self.swept.get()) < MAX_AGE / 4 {
      return;
    }
    self.swept.set(frame);
    let mut tiles = self.tiles.borrow_mut();
    // Glyph instances read whole tiles, so a tile origin finds them. Copied spans read tiles without
    // asking the atlas, so the scene keeps its tiles.
    let place = |tile: Tile| {
      (
        matches!(tile.kind, PageKind::Color),
        tile.page,
        tile.rect.origin,
      )
    };
    let mut unread: FxHashMap<_, (u32, usize)> = (tiles.iter())
      .filter(|(key, _)| matches!(key, TileKey::Glyph(_)))
      .filter_map(|(_, entry)| {
        let tile = entry.tile?;
        Some((
          place(tile),
          (frame.wrapping_sub(entry.used.get()), pixels(&tile)),
        ))
      })
      .collect();
    for (color, page, texels) in read {
      unread.remove(&(color, page, texels.origin.map(|value| value as i32)));
    }
    // Old glyphs go, and then the least recently used ones until a quarter of the budget is free.
    let mut ages: Vec<_> = unread.values().copied().collect();
    ages.sort_unstable_by_key(|&(age, _)| std::cmp::Reverse(age));
    let (mut over, mut cut) = (
      glyph_pixels.saturating_sub(MAX_GLYPH_PIXELS * 3 / 4),
      u32::MAX,
    );
    for (age, size) in ages {
      if age < MAX_AGE && over == 0 {
        break;
      }
      (over, cut) = (over.saturating_sub(size), age);
    }
    let mut retired = self.retired.borrow_mut();
    tiles.retain(|key, entry| {
      if !matches!(key, TileKey::Glyph(_)) {
        return true;
      }
      let Some(tile) = entry.tile else {
        return frame.wrapping_sub(entry.used.get()) < MAX_AGE;
      };
      match unread.get(&place(tile)) {
        Some(&(age, _)) if age >= cut => {
          glyph_pixels -= pixels(&tile);
          retired.push_back((PENDING_SUBMISSION, tile));
          false
        }
        Some(_) => true,
        None => {
          entry.used.set(frame);
          true
        }
      }
    });
    self.glyph_pixels.set(glyph_pixels);
  }

  pub fn free_retired(&self) {
    let (submitted, _) = self.pages.borrow().submissions();
    for spares in self.streams.borrow_mut().values_mut() {
      for (serial, ..) in &mut spares.tiles {
        if *serial == PENDING_SUBMISSION {
          *serial = submitted;
        }
      }
    }
    let mut retired = self.retired.borrow_mut();
    if retired.is_empty() {
      return;
    }
    let mut pages = self.pages.borrow_mut();
    let (submitted, complete) = pages.submissions();
    for (serial, _) in retired
      .iter_mut()
      .rev()
      .take_while(|entry| entry.0 == PENDING_SUBMISSION)
    {
      *serial = submitted;
    }
    while let Some((_, tile)) = retired.pop_front_if(|entry| entry.0 <= complete) {
      self.free(&mut pages, tile);
    }
  }

  pub fn release(&self, read: impl IntoIterator<Item = (bool, u32, Rect<f32>)>) {
    self.drop_spares(0);
    self.release_images(read, 2);
    self.free_retired();
    self.pages.borrow_mut().trim();
  }

  // Frees the images unused for `age` frames. The tiles of the last frame and of `scene`, whose spans the next
  // paint can copy, must stay.
  fn release_images(&self, read: impl IntoIterator<Item = (bool, u32, Rect<f32>)>, age: u32) {
    let frame = self.frame.get();
    let mut tiles = self.tiles.borrow_mut();
    let old = |key: &TileKey, entry: &Entry| {
      matches!(key, TileKey::Image(_))
        && !entry.held.get()
        && frame.wrapping_sub(entry.used.get()) >= age
    };
    // Images can draw a part of their tile.
    let mut unread: FxHashMap<u32, Vec<Rect<i32>>> = FxHashMap::default();
    for tile in (tiles.iter())
      .filter(|(key, entry)| old(key, entry))
      .filter_map(|(_, entry)| entry.tile)
    {
      unread.entry(tile.page).or_default().push(tile.rect);
    }
    for (color, page, texels) in read {
      if unread.is_empty() {
        break;
      }
      let Some(rects) = unread.get_mut(&page).filter(|_| color) else {
        continue;
      };
      let texels = texels.map(|value| value as i32);
      rects.retain(|rect| !rect.intersects(texels));
      if rects.is_empty() {
        unread.remove(&page);
      }
    }
    // Tiles of a page don't overlap, so an origin finds one.
    let unread: FxHashSet<_> = (unread.into_iter())
      .flat_map(|(page, rects)| rects.into_iter().map(move |rect| (page, rect.origin)))
      .collect();
    let mut retired = self.retired.borrow_mut();
    tiles.retain(|key, entry| {
      if !old(key, entry) {
        return true;
      }
      let Some(tile) = entry.tile else {
        return false;
      };
      if !unread.contains(&(tile.page, tile.rect.origin)) {
        return true;
      }
      retired.push_back((PENDING_SUBMISSION, tile));
      false
    });
  }

  #[cfg(not(target_os = "macos"))]
  pub fn clear(&self, pages: B) {
    self.tiles.borrow_mut().clear();
    self.retired.borrow_mut().clear();
    self.streams.borrow_mut().clear();
    self.glyph_pixels.set(0);
    self.freed.borrow_mut().clear();
    *self.fresh.borrow_mut() = None;
    self.evicted.set(true);
    *self.pages.borrow_mut() = pages;
  }
}

pub(crate) struct PageList<T> {
  pages: Vec<Option<(Packer, T)>>,
  free: Vec<usize>,
  spare: Option<usize>,
}

impl<T> Default for PageList<T> {
  fn default() -> Self {
    Self {
      pages: Vec::new(),
      free: Vec::new(),
      spare: None,
    }
  }
}

impl<T> PageList<T> {
  #[cfg(any(target_os = "macos", target_os = "linux"))]
  pub(crate) fn pages(&self) -> impl Iterator<Item = &T> {
    self.pages.iter().flatten().map(|(_, page)| page)
  }

  pub fn get(&self, index: usize) -> Option<&T> {
    self.pages.get(index)?.as_ref().map(|(_, page)| page)
  }

  fn is_empty(&self, index: usize) -> bool {
    self
      .pages
      .get(index)
      .and_then(Option::as_ref)
      .is_some_and(|(packer, _)| packer.live == 0)
  }

  pub fn free(&mut self, index: usize, id: u32) -> bool {
    let Some((packer, _)) = self.pages.get_mut(index).and_then(Option::as_mut) else {
      return false;
    };
    if !packer.free(id) {
      return false;
    }
    if let Some(old) = self.spare.replace(index)
      && old != index
      && self.is_empty(old)
    {
      self.pages[old] = None;
      self.free.push(old);
    }
    true
  }

  // True when it dropped a page.
  pub fn trim(&mut self) -> bool {
    let index = self.spare.take().filter(|&index| self.is_empty(index));
    if let Some(index) = index {
      self.pages[index] = None;
      self.free.push(index);
    }
    index.is_some()
  }

  pub fn allocate(
    &mut self,
    size: Size<i32>,
    page: impl FnOnce(Size<i32>) -> Result<T>,
  ) -> Result<(usize, &T, Rect<i32>, u32)> {
    let found = (0..self.pages.len()).rev().find_map(|index| {
      let (packer, _) = self.pages[index].as_mut()?;
      packer.allocate(size).map(|(rect, id)| (index, rect, id))
    });
    let (index, rect, id) = match found {
      Some(found) => found,
      None => {
        let side = page_size(size);
        let mut packer = Packer::new(side);
        let (rect, id) = packer.allocate(size).context("a new page has no room")?;
        let page = Some((packer, page(side)?));
        let index = match self.free.pop() {
          Some(index) => {
            self.pages[index] = page;
            index
          }
          None => {
            self.pages.push(page);
            self.pages.len() - 1
          }
        };
        (index, rect, id)
      }
    };
    let (_, page) = self.pages[index].as_ref().context("atlas page")?;
    Ok((index, page, rect, id))
  }
}

struct Packer {
  allocator: etagere::BucketedAtlasAllocator,
  size: Size<i32>,
  live: usize,
}

// Tiles up to half a shared page share pages. A larger tile gets a page of its own size, so it never keeps
// a large page alive for one small tile, or leaves most of a shared page empty.
fn page_size(tile: Size<i32>) -> Size<i32> {
  if tile.width <= MIN_TEXTURE_SIDE / 2 && tile.height <= MIN_TEXTURE_SIDE / 2 {
    Size::new(MIN_TEXTURE_SIDE, MIN_TEXTURE_SIDE)
  } else {
    tile
  }
}

impl Packer {
  fn new(size: Size<i32>) -> Self {
    Self {
      allocator: etagere::BucketedAtlasAllocator::new(etagere::size2(size.width, size.height)),
      size,
      live: 0,
    }
  }

  // True when the page holds no tile after this.
  fn free(&mut self, id: u32) -> bool {
    self.allocator.deallocate(etagere::AllocId::deserialize(id));
    self.live = self.live.saturating_sub(1);
    self.live == 0
  }

  fn allocate(&mut self, size: Size<i32>) -> Option<(crate::Rect<i32>, u32)> {
    // Keep small tiles off large pages so an icon cannot retain a large texture.
    if page_size(size) != self.size {
      return None;
    }
    let allocation = self
      .allocator
      .allocate(etagere::size2(size.width, size.height))?;
    self.live += 1;
    let origin = allocation.rectangle.min;
    Some((
      crate::Rect::new(crate::point(origin.x, origin.y), size),
      allocation.id.serialize(),
    ))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::Scene;
  use crate::gpu::{GLYPH, IMAGE, Instance};

  #[derive(Default)]
  struct Fake {
    list: PageList<Size<i32>>,
    made: usize,
    freed: Vec<Tile>,
    submissions: (u64, u64),
    written: Vec<Rect<i32>>,
  }

  fn raster(width: i32, height: i32) -> Option<Raster<Cow<'static, [u8]>>> {
    let size = Size::new(width, height);
    let bytes = vec![0; width.max(0) as usize * height.max(0) as usize * 4];
    Some((Rect::new(Default::default(), size), size, bytes.into()))
  }

  impl PageStore for Fake {
    fn submissions(&self) -> (u64, u64) {
      self.submissions
    }

    fn insert(
      &mut self,
      _: PageKind,
      size: Size<i32>,
      _: &[u8],
    ) -> Result<(usize, Rect<i32>, u32)> {
      let made = &mut self.made;
      let (index, _, rect, id) = self.list.allocate(size, |size| {
        *made += 1;
        Ok(size)
      })?;
      Ok((index, rect, id))
    }

    fn max_side(&self) -> i32 {
      16384
    }

    #[cfg(target_os = "linux")]
    fn insert_surface(
      &mut self,
      _: Size<i32>,
      _: &std::sync::Arc<dyn crate::Surface>,
    ) -> Result<(usize, Rect<i32>, u32)> {
      anyhow::bail!("no surfaces")
    }

    fn write(&mut self, _: Tile, rect: Rect<i32>, _: &[u8], _: usize) {
      self.written.push(rect);
    }

    fn ordered(&self) -> bool {
      self.submissions == (0, 0)
    }

    fn remove(&mut self, tile: Tile) {
      self.freed.push(tile);
      self.list.free(tile.page as usize, tile.id);
    }

    fn trim(&mut self) {
      self.list.trim();
    }
  }

  #[test]
  fn small_tiles_stay_out_of_pages_made_for_big_ones() {
    let atlas = Atlas::new(Fake::default());
    let insert = |id, width, height| {
      atlas
        .get_or_insert_with(&TileKey::Image(id), &mut || Ok(raster(width, height)))
        .unwrap()
        .0
    };
    let big = insert(1, 1686, 1024);
    let icon = insert(2, 32, 32);
    assert_ne!(big.page, icon.page);
    assert_eq!(atlas.pages.borrow().made, 2);
    // Tiles above half a shared page get a page of their own size, so a small tile can't hold a mostly empty
    // shared page.
    for (id, width, height) in [
      (3, 1100, 37),
      (4, 1100, 1),
      (5, 37, 1100),
      (6, 16384, 3),
      (7, 800, 600),
      (8, 513, 4),
    ] {
      let tile = insert(id, width, height);
      assert_eq!(tile.rect.size, Size::new(width, height));
      let backend = atlas.pages.borrow();
      let page = backend.list.get(tile.page as usize).unwrap();
      assert_eq!(*page, Size::new(width, height));
    }
    atlas.remove(&TileKey::Image(1));
    atlas.finish_frame([]);
    atlas.finish_frame([]);
    atlas.finish_frame([]);
    let backend = atlas.pages.borrow();
    assert!(backend.list.is_empty(big.page as usize));
  }

  #[test]
  fn quiet_release_keeps_the_tiles_of_the_last_frame() {
    let atlas = Atlas::new(Fake::default());
    let insert = |id| {
      atlas
        .get_or_insert_with(&TileKey::Image(id), &mut || Ok(raster(8, 8)))
        .unwrap()
        .0
    };
    insert(1);
    insert(2);
    atlas.finish_frame([]);
    let shown = insert(2);
    atlas.finish_frame([]);
    atlas.release([]);
    {
      let freed = &atlas.pages.borrow().freed;
      assert_eq!(freed.len(), 1);
      assert_ne!(freed[0].id, shown.id);
    }
    assert!(atlas.tiles.borrow().get(&TileKey::Image(1)).is_none());
    let page = shown.page as usize;
    atlas.remove(&TileKey::Image(2));
    atlas.release([]);
    assert!(
      atlas.pages.borrow().list.pages[page].is_none(),
      "the spare empty page goes"
    );
  }

  #[test]
  fn skipped_draws_do_not_complete_a_submission() {
    let atlas = Atlas::new(Fake::default());
    atlas.get_or_insert_with(&TileKey::Image(1), &mut || Ok(raster(8, 8)));
    atlas.remove(&TileKey::Image(1));
    atlas.pages.borrow_mut().submissions = (7, 6);
    for _ in 0..5 {
      atlas.finish_frame([]);
    }
    atlas.release([]);
    assert!(atlas.pages.borrow().freed.is_empty());
    atlas.pages.borrow_mut().submissions = (9, 7);
    atlas.finish_frame([]);
    assert_eq!(atlas.pages.borrow().freed.len(), 1);
  }

  #[test]
  fn replaced_frames_reuse_textures_after_frames_in_flight() {
    let atlas = Atlas::new(Fake::default());
    let mut inserted = Vec::new();
    for frame in 0..30u64 {
      if frame > 0 {
        atlas.remove(&TileKey::Image(frame - 1));
      }
      let tile = atlas
        .get_or_insert_with(&TileKey::Image(frame), &mut || Ok(raster(1920, 1080)))
        .unwrap()
        .0;
      inserted.push(tile);
      atlas.pages.borrow_mut().submissions = (frame, frame.saturating_sub(2));
      atlas.finish_frame([]);
      let backend = atlas.pages.borrow();
      assert_eq!(backend.freed.len() as u64, frame.saturating_sub(2));
      let key = |tile: &Tile| (tile.page, tile.id, tile.rect);
      assert!(
        backend
          .freed
          .iter()
          .map(key)
          .eq(inserted.iter().map(key).take(backend.freed.len()))
      );
    }
    assert!(atlas.pages.borrow().made <= 4);
    let tile = atlas
      .get_or_insert_with(&TileKey::Image(1000), &mut || Ok(raster(10, 10)))
      .unwrap()
      .0;
    let backend = atlas.pages.borrow();
    let texture = backend.list.get(tile.page as usize).unwrap();
    assert_eq!(*texture, Size::new(1024, 1024));
  }

  fn sprite(kind: u32, tile: Tile) -> Instance {
    Instance {
      rect: [0., 0., 10., 10.],
      clip: [0., 0., 100., 100.],
      aux: tile.rect.map(|value| value as f32).to_array(),
      info: [kind as f32, 0., 1., tile.page as f32],
      ..Default::default()
    }
  }

  fn glyph(id: u16) -> TileKey {
    TileKey::Glyph(GlyphRaster {
      font: 0,
      glyph: id,
      size: crate::Pixels(12.),
      scale: 2.,
      subpixel: 0,
      emoji: false,
      dilation: 0,
      stroke: 0.,
      join: crate::text::Join::TEXT,
    })
  }

  // Release builds copy spans of the last paint, which read tiles without asking the atlas.
  #[test]
  fn copied_spans_keep_their_tiles() {
    let atlas = Atlas::new(Fake::default());
    let insert = |key: &TileKey| {
      (atlas.get_or_insert_with(key, &mut || Ok(raster(8, 8))))
        .unwrap()
        .0
    };
    let (shown, gone) = (insert(&glyph(1)), insert(&glyph(2)));
    let (photo, hidden) = (insert(&TileKey::Image(1)), insert(&TileKey::Image(2)));
    let mut scene = Scene::default();
    scene.begin_paint(0, &mut Vec::new());
    let mark = scene.mark();
    scene.push(sprite(GLYPH, shown));
    let mut cropped = sprite(IMAGE, photo);
    let origin = photo.rect.origin.map(|value| value as f32 + 2.);
    cropped.aux = [origin.x, origin.y, 4., 4.];
    scene.push(cropped);
    let mut span = scene.span(mark).unwrap();
    scene.push(sprite(GLYPH, gone));
    scene.push(sprite(IMAGE, hidden));
    atlas.finish_frame(scene.texels());
    let mut retired_at = None;
    for pass in 1..=MAX_AGE * 2 {
      scene.clear();
      scene.begin_paint(pass, &mut Vec::new());
      span = scene.replay(&span).unwrap();
      atlas.glyph_pixels.set(MAX_GLYPH_PIXELS + 1);
      atlas.finish_frame(scene.texels());
      let freed = (atlas.pages.borrow().freed.iter()).any(|tile| tile.id == gone.id);
      if atlas.tiles.borrow().get(&glyph(2)).is_none() {
        let at = *retired_at.get_or_insert(pass);
        assert_eq!(
          freed,
          pass > at,
          "the ordered backend frees swept glyphs at the next boundary"
        );
      }
    }
    assert!(retired_at.is_some());
    assert!(atlas.tiles.borrow().get(&glyph(1)).is_some());
    assert!(!atlas.evicted(), "copies never read the swept glyph");
    {
      atlas.release(scene.texels());
      let tiles = atlas.tiles.borrow();
      assert!(tiles.get(&TileKey::Image(1)).is_some());
      assert!(tiles.get(&TileKey::Image(2)).is_none());
      assert!(!atlas.evicted());
    }
    // A removed tile stops only the copies that read it.
    scene.clear();
    scene.begin_paint(MAX_AGE * 2 + 1, &mut Vec::new());
    let photo_span = scene.replay(&span).unwrap();
    let mark = scene.mark();
    scene.push(sprite(GLYPH, shown));
    let glyph_span = scene.span(mark).unwrap();
    scene.clear();
    atlas.remove(&TileKey::Image(1));
    let mut removed = Vec::new();
    assert!(!atlas.take_removed(&mut removed));
    scene.begin_paint(MAX_AGE * 2 + 2, &mut removed);
    assert!(
      scene.replay(&glyph_span).is_some(),
      "the glyph copy reads no removed tile"
    );
    assert!(
      scene.replay(&photo_span).is_none(),
      "the photo copy reads it"
    );
  }

  #[test]
  fn glyphs_over_the_budget_go_least_recently_used_first() {
    let atlas = Atlas::new(Fake::default());
    for id in 1..=6 {
      atlas.get_or_insert_with(&glyph(id), &mut || Ok(raster(1024, 1024)));
      atlas.finish_frame([]);
    }
    while atlas.frame.get() <= MAX_AGE / 4 {
      atlas.finish_frame([]);
    }
    let tiles = atlas.tiles.borrow();
    let kept: Vec<_> = (1..=6)
      .filter(|&id| tiles.contains_key(&glyph(id)))
      .collect();
    assert_eq!(kept, [4, 5, 6]);
    assert_eq!(atlas.glyph_pixels.get(), 3 << 20);
  }

  #[test]
  fn unused_images_over_the_budget_go_while_frames_run() {
    let atlas = Atlas::new(Fake::default());
    let insert = |id, side| {
      (atlas.get_or_insert_with(&TileKey::Image(id), &mut || Ok(raster(side, side))))
        .unwrap()
        .0
    };
    let big = insert(1, 6000);
    for _ in 0..MAX_AGE * 2 {
      insert(2, 8);
      atlas.finish_frame([]);
    }
    let tiles = atlas.tiles.borrow();
    assert!(tiles.get(&TileKey::Image(1)).is_none());
    assert!(tiles.get(&TileKey::Image(2)).is_some());
    assert!(
      atlas
        .pages
        .borrow()
        .freed
        .iter()
        .any(|tile| tile.id == big.id && tile.page == big.page)
    );
  }

  #[test]
  fn stream_frames_write_only_their_change_into_old_tiles() {
    let frame = |id: u64, frame: u64, changed: [u32; 4]| {
      crate::RenderImage::new_premultiplied(64, 32, vec![0; 64 * 32 * 4])
        .streamed(crate::Stream {
          id: 7,
          frame,
          changed,
        })
        .with_id(id)
    };
    for ordered in [true, false] {
      let atlas = Atlas::new(Fake::default());
      if !ordered {
        atlas.pages.borrow_mut().submissions = (1, 0);
      }
      let mut last = frame(100, 1, [0, 0, 64, 32]);
      atlas.insert_image(&last).unwrap();
      atlas.finish_frame([]);
      for index in 2..10u64 {
        atlas.remove_image(&last);
        last = frame(100 + index, index, [4, 2, 8, 6]);
        atlas.insert_image(&last).unwrap();
        let mut pages = atlas.pages.borrow_mut();
        pages.submissions = if ordered { (0, 0) } else { (index, index - 1) };
        drop(pages);
        atlas.finish_frame([]);
      }
      let pages = atlas.pages.borrow();
      assert_eq!(pages.made, 1, "frames share one page");
      assert!(pages.freed.is_empty(), "old frames keep their tiles");
      assert!(!pages.written.is_empty());
      assert!(
        pages
          .written
          .iter()
          .all(|rect| rect.size.width <= 4 && rect.size.height <= 4),
        "{:?}",
        pages.written
      );
      drop(pages);
      // A skipped frame uploads all of it.
      atlas.remove_image(&last);
      atlas.insert_image(&frame(200, 20, [4, 2, 8, 6])).unwrap();
      let written = atlas.pages.borrow().written.last().copied().unwrap();
      assert_eq!(written.size, Size::new(64, 32));
      atlas.release([]);
      assert!(atlas.streams.borrow().is_empty());
    }
  }

  #[test]
  fn precise_images_keep_fractional_rows_in_the_atlas_only() {
    let atlas = Atlas::new(Fake::default());
    let image = crate::RenderImage::new_precise(1, 1, vec![2, 5, 0, 8, 247, 214, 128, 119]);
    assert_eq!(image.size(), Size::new(1, 1));
    assert_eq!(image.bytes(), &[2, 5, 0, 8]);
    let tile = atlas.insert_image(&image).unwrap();
    assert_eq!(tile.rect.size, Size::new(1, 2));
    let stub = image.without_bytes();
    assert!(stub.bytes().is_empty());
    assert_eq!(atlas.insert_image(&stub).unwrap().rect, tile.rect);
    assert_eq!(image.into_bytes(), [2, 5, 0, 8]);

    let fine =
      crate::RenderImage::new_precise(1, 1, vec![2, 5, 0, 8, 247, 214, 128, 119, 1, 2, 3, 4]);
    assert_eq!(
      atlas.insert_image(&fine).unwrap().rect.size,
      Size::new(1, 3)
    );
    assert_eq!(fine.into_bytes(), [2, 5, 0, 8]);

    let tall = crate::RenderImage::new_precise(1, 8193, vec![0; 8193 * 8]);
    assert_eq!(atlas.insert_image(&tall).unwrap().rect.size, tall.size());
  }

  #[test]
  fn held_tiles_stay_at_release_until_their_image_goes() {
    let atlas = Atlas::new(Fake::default());
    let image = crate::RenderImage::new(8, 8, vec![0; 256]);
    atlas.insert_image(&image).unwrap();
    assert!(atlas.hold_image(&image));
    let stub = image.without_bytes();
    for _ in 0..3 {
      atlas.finish_frame([]);
    }
    atlas.release([]);
    assert!(atlas.has_image(&stub), "the tile has the only pixels");
    assert!(atlas.insert_image(&stub).is_some());
    atlas.remove_image(&stub);
    assert!(!atlas.has_image(&stub));
  }

  #[test]
  fn freed_places_are_fresh_for_a_while() {
    let atlas = Atlas::new(Fake::default());
    let scene = Scene::default();
    let insert = |id| {
      (atlas.get_or_insert_with(&TileKey::Image(id), &mut || Ok(raster(8, 8))))
        .unwrap()
        .0
    };
    let old = insert(1);
    atlas.remove(&TileKey::Image(1));
    atlas.finish_frame(scene.texels());
    assert_eq!(insert(2).rect, old.rect);
    assert_eq!(atlas.take_fresh().unwrap().len(), 1);
    for _ in 0..MAX_AGE {
      atlas.finish_frame(scene.texels());
    }
    assert!(atlas.freed.borrow().is_empty());
  }

  #[test]
  fn glyph_sweeps_that_free_nothing_wait() {
    let atlas = Atlas::new(Fake::default());
    atlas.glyph_pixels.set(MAX_GLYPH_PIXELS + 1);
    let mut sweeps = Vec::new();
    for _ in 0..46 {
      let before = atlas.swept.get();
      atlas.finish_frame([]);
      if atlas.swept.get() != before {
        sweeps.push(atlas.swept.get());
      }
    }
    assert_eq!(sweeps, [MAX_AGE / 4, MAX_AGE / 2, MAX_AGE / 4 * 3]);
  }

  #[test]
  fn failed_and_oversized_tiles_build_once_and_make_no_texture() {
    let atlas = Atlas::new(Fake::default());
    let builds = Cell::new(0);
    for _ in 0..3 {
      let tile = atlas.get_or_insert_with(&TileKey::Image(1), &mut || {
        builds.set(builds.get() + 1);
        Ok(raster(16385, 10))
      });
      assert!(tile.is_none());
      let tile = atlas.get_or_insert_with(&TileKey::Image(2), &mut || {
        builds.set(builds.get() + 1);
        Err(anyhow::anyhow!("no pixels"))
      });
      assert!(tile.is_none());
      atlas.finish_frame([]);
    }
    assert_eq!(builds.get(), 2);
    assert_eq!(atlas.pages.borrow().made, 0);
    atlas.remove(&TileKey::Image(1));
    assert!(
      atlas
        .get_or_insert_with(&TileKey::Image(1), &mut || Ok(raster(16384, 10)))
        .is_some()
    );
  }
}
