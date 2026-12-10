use crate::{Pixels, Point};
use std::{ops::Range, path::PathBuf};

/// `COMMAND` is Cmd on macOS and the Windows or Super key elsewhere.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Modifiers(u8);

impl Modifiers {
  pub const NONE: Self = Self(0);
  pub const CTRL: Self = Self(1);
  pub const ALT: Self = Self(2);
  pub const SHIFT: Self = Self(4);
  pub const COMMAND: Self = Self(8);
  pub const FN: Self = Self(16);

  pub fn ctrl(self) -> bool {
    self.has(Self::CTRL)
  }
  pub fn alt(self) -> bool {
    self.has(Self::ALT)
  }
  pub fn shift(self) -> bool {
    self.has(Self::SHIFT)
  }
  pub fn command(self) -> bool {
    self.has(Self::COMMAND)
  }
  pub fn function(self) -> bool {
    self.has(Self::FN)
  }
  pub fn has(self, keys: Self) -> bool {
    self.0 & keys.0 == keys.0
  }
  pub const fn plus(self, keys: Self) -> Self {
    Self(self.0 | keys.0)
  }
  pub fn with(self, keys: Self, on: bool) -> Self {
    Self(if on {
      self.0 | keys.0
    } else {
      self.0 & !keys.0
    })
  }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Key {
  pub name: String,
  pub text: Option<String>,
  /// The `KeyboardEvent.code` of the physical key, or empty when the platform does not tell it.
  pub code: &'static str,
}

/// The `KeyboardEvent.code` of a PC scan code of set 1, which is also the Linux evdev code up to 88.
#[cfg(not(target_os = "macos"))]
pub(crate) fn scan_code(scan: u32) -> &'static str {
  const CODES: [&str; 89] = [
    "",
    "Escape",
    "Digit1",
    "Digit2",
    "Digit3",
    "Digit4",
    "Digit5",
    "Digit6",
    "Digit7",
    "Digit8",
    "Digit9",
    "Digit0",
    "Minus",
    "Equal",
    "Backspace",
    "Tab",
    "KeyQ",
    "KeyW",
    "KeyE",
    "KeyR",
    "KeyT",
    "KeyY",
    "KeyU",
    "KeyI",
    "KeyO",
    "KeyP",
    "BracketLeft",
    "BracketRight",
    "Enter",
    "ControlLeft",
    "KeyA",
    "KeyS",
    "KeyD",
    "KeyF",
    "KeyG",
    "KeyH",
    "KeyJ",
    "KeyK",
    "KeyL",
    "Semicolon",
    "Quote",
    "Backquote",
    "ShiftLeft",
    "Backslash",
    "KeyZ",
    "KeyX",
    "KeyC",
    "KeyV",
    "KeyB",
    "KeyN",
    "KeyM",
    "Comma",
    "Period",
    "Slash",
    "ShiftRight",
    "NumpadMultiply",
    "AltLeft",
    "Space",
    "CapsLock",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "NumLock",
    "ScrollLock",
    "Numpad7",
    "Numpad8",
    "Numpad9",
    "NumpadSubtract",
    "Numpad4",
    "Numpad5",
    "Numpad6",
    "NumpadAdd",
    "Numpad1",
    "Numpad2",
    "Numpad3",
    "Numpad0",
    "NumpadDecimal",
    "",
    "",
    "IntlBackslash",
    "F11",
    "F12",
  ];
  CODES.get(scan as usize).copied().unwrap_or("")
}

impl Key {
  /// `ctrl-` is the minus key. A single uppercase letter adds shift.
  pub fn parse(source: &str) -> Option<(Self, Modifiers)> {
    let modifier = |word: &str| match word {
      "ctrl" => Some(Modifiers::CTRL),
      "alt" => Some(Modifiers::ALT),
      "shift" => Some(Modifiers::SHIFT),
      "fn" => Some(Modifiers::FN),
      "cmd" | "super" | "win" => Some(Modifiers::COMMAND),
      "secondary" if cfg!(target_os = "macos") => Some(Modifiers::COMMAND),
      "secondary" => Some(Modifiers::CTRL),
      _ => None,
    };
    let (head, last) = source.rsplit_once('-').unwrap_or(("", source));
    let mut held = Modifiers::NONE;
    if source.contains('-') {
      for word in head.split('-') {
        held = held.plus(modifier(&word.to_ascii_lowercase())?);
      }
    }
    let name = match last {
      "" if !source.is_empty() => "-".to_owned(),
      _ if modifier(&last.to_ascii_lowercase()).is_some() => return None,
      _ if last.eq_ignore_ascii_case("esc") => "escape".to_owned(),
      _ => {
        if last.len() == 1 && last.as_bytes()[0].is_ascii_uppercase() {
          held = held.plus(Modifiers::SHIFT);
        }
        last.to_ascii_lowercase()
      }
    };
    let text =
      (name.chars().count() == 1 && !held.ctrl() && !held.command()).then(|| match held.shift() {
        true => name.to_uppercase(),
        false => name.clone(),
      });
    Some((
      Self {
        name,
        text,
        code: "",
      },
      held,
    ))
  }
}

/// Numbered like the DOM `button` field.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum Button {
  Left,
  Middle,
  Right,
  Back,
  Forward,
}

/// `None` is a wheel without gestures.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum WheelPhase {
  #[default]
  None,
  Began,
  Changed,
  Ended,
  Momentum,
  MomentumEnded,
}

/// A pen on a tablet: its pressure from 0 to 1, and its tilt from the vertical in degrees, positive to the right
/// and toward the user.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen {
  pub pressure: f32,
  pub tilt: [f32; 2],
}

/// Positions are in window pixels from the top left of the content.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
  KeyDown {
    key: Key,
    modifiers: Modifiers,
    repeat: bool,
    // An input method takes the key. The page sees it as `Process`.
    ime: bool,
  },
  KeyUp {
    key: Key,
    modifiers: Modifiers,
    ime: bool,
  },
  ModifiersChanged {
    modifiers: Modifiers,
  },
  PointerDown {
    at: Point<Pixels>,
    button: Button,
    modifiers: Modifiers,
    clicks: usize,
    pen: Option<Pen>,
  },
  PointerUp {
    at: Point<Pixels>,
    button: Button,
    modifiers: Modifiers,
    clicks: usize,
    pen: Option<Pen>,
  },
  PointerMove {
    at: Point<Pixels>,
    held: Option<Button>,
    modifiers: Modifiers,
    pen: Option<Pen>,
  },
  PointerLeave {
    at: Point<Pixels>,
  },
  // `delta` is in lines when `lines` is set, else in pixels from a precise device like a trackpad.
  Wheel {
    at: Point<Pixels>,
    delta: Point<f32>,
    lines: bool,
    phase: WheelPhase,
    modifiers: Modifiers,
  },
  // A trackpad pinch, with the scale of this step. Pages get it as a wheel with `ctrlKey`, as in Chrome.
  Pinch {
    at: Point<Pixels>,
    scale: f32,
    modifiers: Modifiers,
  },
  // A drag from another app: files, or the page types of its data, like `text/plain`. Its data comes at the drop.
  FileEnter {
    at: Point<Pixels>,
    paths: Vec<PathBuf>,
    types: Vec<String>,
  },
  FileOver {
    at: Point<Pixels>,
  },
  FileDrop {
    at: Point<Pixels>,
    items: Vec<(String, Vec<u8>)>,
  },
  FileLeave,
}

impl Event {
  pub fn at(&self) -> Option<Point<Pixels>> {
    let (Self::PointerDown { at, .. }
    | Self::PointerUp { at, .. }
    | Self::PointerMove { at, .. }
    | Self::PointerLeave { at }
    | Self::Wheel { at, .. }
    | Self::Pinch { at, .. }
    | Self::FileEnter { at, .. }
    | Self::FileOver { at }
    | Self::FileDrop { at, .. }) = self
    else {
      return None;
    };
    Some(*at)
  }

  pub fn modifiers(&self) -> Option<Modifiers> {
    match self {
      Self::KeyDown { modifiers, .. }
      | Self::KeyUp { modifiers, .. }
      | Self::ModifiersChanged { modifiers, .. }
      | Self::PointerDown { modifiers, .. }
      | Self::PointerUp { modifiers, .. }
      | Self::PointerMove { modifiers, .. }
      | Self::Wheel { modifiers, .. }
      | Self::Pinch { modifiers, .. } => Some(*modifiers),
      _ => None,
    }
  }

  pub(crate) fn targets_regions(&self) -> bool {
    matches!(
      self,
      Self::PointerDown { .. }
        | Self::PointerUp { .. }
        | Self::PointerMove { .. }
        | Self::PointerLeave { .. }
        | Self::Wheel { .. }
        | Self::Pinch { .. }
    )
  }

  // Window pixels become page pixels at this zoom.
  pub(crate) fn unzoom(&mut self, zoom: f32) {
    if let Self::Wheel {
      delta,
      lines: false,
      ..
    } = self
    {
      *delta = delta.map(|value| value / zoom);
    }
    if let Self::PointerDown { at, .. }
    | Self::PointerUp { at, .. }
    | Self::PointerMove { at, .. }
    | Self::PointerLeave { at }
    | Self::Wheel { at, .. }
    | Self::Pinch { at, .. }
    | Self::FileEnter { at, .. }
    | Self::FileOver { at }
    | Self::FileDrop { at, .. } = self
    {
      *at = *at / zoom;
    }
  }
}

/// A selection in UTF-16 offsets. `reversed` when it was made backward, so its focus is at the start.
#[derive(Clone, Debug, PartialEq)]
pub struct Utf16Selection {
  pub range: Range<usize>,
  pub reversed: bool,
}

#[cfg(test)]
mod tests {
  use super::{Key, Modifiers};

  fn parse(source: &str) -> Option<(String, Option<String>, Modifiers)> {
    Key::parse(source).map(|(key, held)| (key.name, key.text, held))
  }

  #[test]
  fn accelerators_give_the_key_its_text_and_modifiers() {
    let key =
      |name: &str, text: Option<&str>, held| Some((name.to_owned(), text.map(str::to_owned), held));
    assert_eq!(parse("a"), key("a", Some("a"), Modifiers::NONE));
    assert_eq!(parse("A"), key("a", Some("A"), Modifiers::SHIFT));
    assert_eq!(
      parse("Shift-Alt-x"),
      key("x", Some("X"), Modifiers::SHIFT.plus(Modifiers::ALT))
    );
    assert_eq!(parse("cmd-s"), key("s", None, Modifiers::COMMAND));
    assert_eq!(parse("super-s"), parse("win-s"));
    assert_eq!(parse("ctrl-"), key("-", None, Modifiers::CTRL));
    assert_eq!(parse("alt-"), key("-", Some("-"), Modifiers::ALT));
    assert_eq!(parse("fn-f12"), key("f12", None, Modifiers::FN));
    assert_eq!(parse("enter"), key("enter", None, Modifiers::NONE));
    assert_eq!(parse("esc"), key("escape", None, Modifiers::NONE));
    assert_eq!(parse("shift-Esc"), key("escape", None, Modifiers::SHIFT));
    let secondary = if cfg!(target_os = "macos") {
      Modifiers::COMMAND
    } else {
      Modifiers::CTRL
    };
    assert_eq!(parse("secondary-c"), key("c", None, secondary));
    for bad in ["ctrl", "a-b", "-", "ctrl--", "ctrl--a", "shift-SHIFT"] {
      assert_eq!(parse(bad), None, "{bad}");
    }
    assert_eq!(parse(""), key("", None, Modifiers::NONE));
  }

  #[test]
  fn modifier_bits_combine_and_clear() {
    let held = Modifiers::CTRL.plus(Modifiers::SHIFT);
    assert!(held.ctrl() && held.shift() && !held.alt() && !held.command());
    assert!(held.has(Modifiers::CTRL) && !held.has(Modifiers::CTRL.plus(Modifiers::ALT)));
    assert_eq!(held.with(Modifiers::CTRL, false), Modifiers::SHIFT);
    assert_eq!(Modifiers::default(), Modifiers::NONE);
  }
}
