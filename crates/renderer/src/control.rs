use crate::{Pixels, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ControlKind {
  Button,
  Switch,
  Slider,
  Stepper,
  Text,
  Search,
  Color,
  Date,
}

/// `seen` is the last page change that the view took, so a value the page did not see yet is not overwritten.
#[derive(Clone, PartialEq)]
pub struct NativeControl {
  pub key: u64,
  pub kind: ControlKind,
  pub bounds: Rect<Pixels>,
  pub clip: Rect<Pixels>,
  /// The CSS zoom of the control and the zoom of the page. The control draws at this scale.
  pub zoom: f32,
  /// The control is the focused element of the page, so it gets the keyboard.
  pub focused: bool,
  pub enabled: bool,
  pub editable: bool,
  pub checked: bool,
  pub dark: Option<bool>,
  pub value: String,
  pub placeholder: String,
  pub min: String,
  pub max: String,
  pub step: String,
  pub seen: u64,
}

/// `focus` is a click that gave the control the keyboard, so the page focuses its element.
pub struct ControlEvent {
  pub key: u64,
  pub seq: u64,
  pub value: Option<String>,
  pub done: bool,
  pub focus: bool,
}

/// Called on the main thread.
pub type ControlSink = std::sync::Arc<dyn Fn(ControlEvent) + Send + Sync>;
