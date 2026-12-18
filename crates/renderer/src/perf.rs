// Stage times and work counts of each frame, for the devtools `profile` tool. While no profile runs, they cost
// one branch for each stage and each count, and read no clock. Debug builds always count, and print one line for
// each frame with `OMAPP_TRACE_LAYOUT=1`.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

macro_rules! named {
  ($name:ident, $names:ident, [$($variant:ident),* $(,)?]) => {
    #[derive(Clone, Copy, Debug)]
    #[repr(u8)]
    pub enum $name { $($variant),* }
    const $names: &[&str] = &[$(stringify!($variant)),*];
  };
}

named!(
  Stage,
  STAGES,
  [
    // Scroll events, animation frame callbacks and resize observers.
    Script, Restyle, // Visibility, animations and change detection before the build.
    Prepare, Build, Commit, Layout, Prepaint, Paint, Diff, Gpu,
    // The work after the GPU submit: the box tree, text and atlas sweeps, captures.
    Finish,
  ]
);

named!(
  Count,
  COUNTS,
  [
    // Renderer
    Passes,
    Settles,
    Builds,
    Layouts,
    Perform,
    Size,
    Hidden,
    Cached,
    Text,
    Prepaints,
    // Layouts for scripts that left the prepaint to the frame.
    Unpainted,
    Keeps,
    Skips,
    Shifts,
    Paints,
    Culls,
    Copies,
    Restarts,
    Instances,
    Hashed,
    Regions,
    Recorded,
    TextLookups,
    TextMisses,
    TextSwept,
    // Bytes written to atlas textures.
    Uploaded,
    // Runtime: build
    Elements,
    Kept,
    Creates,
    // Kept boxes that took new colors in place.
    Recolors,
    Reads,
    Replays,
    Spacers,
    Wakes,
    // Images, bitmaps and SVG images that the check for paint changes hashed.
    ImageHashes,
    // Runtime: style and the slow paths of incremental work
    Restyles,
    FullCascades,
    Restyled,
    Matches,
    FlatLists,
    LogOverflows,
    LogScans,
    WalkFull,
    WalkGiveUps,
    WalkMost,
    FullChanges,
    RewalkScans,
    FullVisibility,
    VisReskipped,
    VisUncascaded,
    VisRewalked,
    VisNoLast,
    VisFlipped,
    FullLists,
    ArenaCopies,
    ArenaBytes,
    // Runtime: host and nodes
    HostCalls,
    Wrappers,
    Removed,
    Released,
    // Sweeps after a JavaScript GC that freed nodes.
    Collections,
    // Paint: instances that copies of spans wrote, and copies that moved.
    Replayed,
    Moved,
    InlineTexts,
    ShareTries,
    ShareHits,
    PlanMisses,
    // Hit tests: full builds of the bounds of the subtrees.
    InkBuilds,
    ReadScans,
    InlineShares,
    // Image files that a canvas decoded on the page thread.
    CanvasDecodes,
  ]
);

const SIZE: usize = STAGES.len() + COUNTS.len();

static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
  static TOTALS: [Cell<u64>; SIZE] = const { [const { Cell::new(0) }; SIZE] };
  // The start of the record, whether a frame runs, and the nanoseconds of the frames without a draw since the last
  // record.
  static BEGUN: Cell<(Option<Instant>, bool, u64)> = const { Cell::new((None, false, 0)) };
  #[cfg(debug_assertions)]
  static MUTED: Cell<bool> = const { Cell::new(false) };
}

#[cfg(debug_assertions)]
static TRACE: std::sync::LazyLock<bool> =
  std::sync::LazyLock::new(|| std::env::var_os("OMAPP_TRACE_LAYOUT").is_some());

/// Turns the timers and counters of all threads on or off.
pub fn set(on: bool) {
  ON.store(on, Relaxed);
}

#[inline]
pub fn on() -> bool {
  ON.load(Relaxed)
}

#[inline]
pub fn counting() -> bool {
  cfg!(debug_assertions) || on()
}

#[cfg(debug_assertions)]
pub fn trace() -> bool {
  *TRACE
}

pub fn add(count: Count, value: u64) {
  #[cfg(debug_assertions)]
  if MUTED.get() {
    return;
  }
  TOTALS.with(|totals| {
    let total = &totals[STAGES.len() + count as usize];
    total.set(total.get() + value);
  });
}

/// The start of a stage, while a profile runs.
#[inline]
pub fn start() -> Option<Instant> {
  on().then(Instant::now)
}

/// Adds the time since `at` to `stage`, and starts the next stage.
#[inline]
pub fn lap(at: &mut Option<Instant>, stage: Stage) {
  if let Some(start) = at {
    let now = Instant::now();
    TOTALS.with(|totals| {
      let total = &totals[stage as usize];
      total.set(total.get() + (now - *start).as_nanos() as u64);
    });
    *start = now;
  }
}

/// Starts a record: a frame, or a layout outside of a frame.
pub fn begin(frame: bool) {
  if on() {
    BEGUN.with(|begun| {
      let (at, framing, carried) = begun.get();
      begun.set((
        at.or_else(|| Some(Instant::now())),
        frame || framing,
        carried,
      ));
    });
  }
}

/// Ends a frame. The work of a frame that drew nothing goes into the next record.
pub fn end_frame() {
  BEGUN.with(|begun| {
    let (at, _, carried) = begun.get();
    let time = at.map_or(0, |at| at.elapsed().as_nanos() as u64);
    begun.set((None, false, carried + time));
  });
}

/// True while a frame runs, so a layout in it is part of the frame.
pub fn framing() -> bool {
  BEGUN.with(|begun| begun.get().1)
}

/// The names of the values that `take` gives, split by spaces: the time of the record and of each stage in
/// nanoseconds, with an `ns:` prefix, then the counts.
pub fn names() -> &'static str {
  static NAMES: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    let mut names = String::from("ns:Total");
    for name in STAGES {
      names += &format!(" ns:{name}");
    }
    for name in COUNTS {
      names += &format!(" {name}");
    }
    names
  });
  &NAMES
}

/// The values of the record since the last one, in the order of `names`. The next record starts.
pub fn take() -> [u64; SIZE + 1] {
  let mut values = [0; SIZE + 1];
  TOTALS.with(|totals| {
    for (value, total) in values[1..].iter_mut().zip(totals) {
      *value = total.replace(0);
    }
  });
  let (at, _, carried) = BEGUN.replace((None, false, 0));
  values[0] = match at {
    Some(at) => carried + at.elapsed().as_nanos() as u64,
    None if carried > 0 => carried,
    None => values[1..=STAGES.len()].iter().sum(),
  };
  values
}

#[cfg(test)]
pub(crate) fn take_count(count: Count) -> u64 {
  TOTALS.with(|totals| totals[STAGES.len() + count as usize].replace(0))
}

// The debug checks build again what a frame keeps, and that work is not counted.
#[cfg(debug_assertions)]
pub fn muted<T>(run: impl FnOnce() -> T) -> T {
  let was = MUTED.replace(true);
  let value = run();
  MUTED.set(was);
  value
}

#[cfg(debug_assertions)]
pub(crate) fn print() {
  if on() {
    return;
  }
  TOTALS.with(|totals| {
    if !*TRACE {
      return totals.iter().for_each(|total| total.set(0));
    }
    let mut line = String::from("LAYOUT");
    for (name, total) in COUNTS.iter().zip(&totals[STAGES.len()..]) {
      line += &format!(" {name}={}", total.replace(0));
    }
    eprintln!("{line}");
  });
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn stages_read_no_clock_while_no_profile_runs() {
    set(false);
    let mut at = start();
    assert!(at.is_none());
    lap(&mut at, Stage::Layout);
    assert_eq!(take()[1 + Stage::Layout as usize], 0);
    set(true);
    let mut at = start();
    std::thread::sleep(std::time::Duration::from_millis(1));
    lap(&mut at, Stage::Layout);
    set(false);
    let values = take();
    assert!(values[1 + Stage::Layout as usize] >= 1_000_000);
    assert_eq!(names().split(' ').count(), values.len());
  }
}
