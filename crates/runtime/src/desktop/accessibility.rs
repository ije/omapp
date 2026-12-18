use crate::{
  css::properties::{Display, Prop},
  dom::{self, INDETERMINATE},
  render::Page,
};
use accesskit::Role;
#[cfg(target_os = "macos")]
use {raw_window_handle::RawWindowHandle, renderer::WindowControl, std::ffi::c_void};
#[cfg(any(not(target_os = "macos"), test))]
pub(super) mod kit;
#[cfg(not(target_os = "macos"))]
type Snapshot = accesskit::TreeUpdate;
#[cfg(target_os = "macos")]
type Snapshot = Vec<u8>;
use rustc_hash::FxHashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// Changes other than focus wait this long after the last snapshot, so animations don't rebuild the tree each frame.
const GAP: Duration = Duration::from_millis(100);

// Whether VoiceOver runs, for the windows of a Rust main.
#[cfg(target_os = "macos")]
pub(super) static VOICE_OVER: std::sync::atomic::AtomicBool =
  std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "macos")]
unsafe extern "C" {
  fn omapp_ax_observe(changed: extern "C" fn(bool)) -> bool;
  fn omapp_ax_title(view: *mut c_void, bytes: *const u8, len: usize);
  fn omapp_ax_update(
    view: *mut c_void,
    window: u64,
    bytes: *const u8,
    len: usize,
    action: extern "C" fn(u64, usize, u64, *const u8, usize),
  );
}

#[cfg(target_os = "macos")]
pub(super) fn observe(main: &super::Main) {
  use std::sync::atomic::Ordering;
  extern "C" fn changed(on: bool) {
    VOICE_OVER.store(on, Ordering::Relaxed);
    super::main::MAIN.with_borrow(|main| {
      let Some(main) = main.upgrade() else {
        return;
      };
      if main.engine.is_some() {
        main.event("accessibilityClient", on.into(), "omapp:accessibility");
      } else {
        main.link.page(super::ToPage::All(
          serde_json::json!({"op":"accessibility","on":on}),
        ));
      }
    });
  }
  // SAFETY: installed on main. AppKit owns the observer for the life of the app.
  let on = unsafe { omapp_ax_observe(changed) };
  VOICE_OVER.store(on, Ordering::Relaxed);
  if on && main.engine.is_some() {
    let _ = main.eval(
      "__omappEvent('accessibilityClient',0,true)",
      "omapp:accessibility",
    );
  }
}

#[cfg(target_os = "macos")]
pub(super) fn title(window: &WindowControl, title: &str) {
  if let Ok(RawWindowHandle::AppKit(handle)) = window.raw_window_handle() {
    // SAFETY: on main, the window keeps the view alive for the call.
    unsafe { omapp_ax_title(handle.ns_view.as_ptr(), title.as_ptr(), title.len()) };
  }
}

#[cfg(target_os = "macos")]
extern "C" fn action(window: u64, node: usize, revision: u64, bytes: *const u8, len: usize) {
  // SAFETY: AppKit keeps the JSON data alive through the callback.
  let data = unsafe { std::slice::from_raw_parts(bytes, len) };
  let Ok(command) = serde_json::from_slice::<serde_json::Value>(data) else {
    return;
  };
  if let Some(main) = super::main::MAIN.with_borrow(std::rc::Weak::upgrade) {
    main.link.page(super::ToPage::Window(
      window,
      serde_json::json!({
        "args": ["accessibilityAction", window, node, revision, command]
      }),
    ));
  }
}

#[derive(Default)]
pub(super) struct Tree {
  pub enabled: bool,
  #[cfg(not(target_os = "macos"))]
  pub kit: kit::State,
  pub(super) last: Option<([u64; 4], Option<usize>, f32)>,
  // A busy main thread only needs the newest frame.
  pending: Option<Arc<Mutex<Option<Snapshot>>>>,
  built: Option<Instant>,
  // A timer waits to build the changes that came within `GAP`.
  pub(super) armed: bool,
  // The user scroll moves that the mirror has.
  pub(super) moves: u64,
}

#[derive(Default)]
#[cfg_attr(target_os = "macos", derive(serde::Serialize))]
struct Element {
  id: usize,
  parent: Option<usize>,
  revision: u64,
  #[cfg_attr(target_os = "macos", serde(serialize_with = "ax_role"))]
  role: Role,
  label: String,
  description: String,
  role_description: Option<String>,
  live: Option<&'static str>,
  placeholder: Option<String>,
  value: Option<String>,
  toggled: Option<u8>,
  expanded: Option<bool>,
  selected: Option<bool>,
  level: Option<usize>,
  required: bool,
  read_only: bool,
  invalid: Option<String>,
  selection: Option<[usize; 2]>,
  bounds: [f32; 4],
  enabled: bool,
  focused: bool,
  focusable: bool,
  pressable: bool,
}

#[cfg(target_os = "macos")]
fn ax_role<S: serde::Serializer>(role: &Role, serializer: S) -> Result<S::Ok, S::Error> {
  use Role::*;
  let pair = match role {
    Button => ("AXButton", ""),
    Link => ("AXLink", ""),
    CheckBox => ("AXCheckBox", ""),
    Switch => ("AXCheckBox", "AXSwitch"),
    RadioButton => ("AXRadioButton", ""),
    RadioGroup => ("AXRadioGroup", ""),
    Heading => ("AXHeading", ""),
    Image => ("AXImage", ""),
    Label => ("AXStaticText", ""),
    TextInput => ("AXTextField", ""),
    SearchInput => ("AXTextField", "AXSearchField"),
    PasswordInput => ("AXTextField", "AXSecureTextField"),
    MultilineTextInput => ("AXTextArea", ""),
    ComboBox => ("AXPopUpButton", ""),
    EditableComboBox => ("AXComboBox", ""),
    List | ListBox => ("AXList", ""),
    ListBoxOption => ("AXRow", ""),
    Tab => ("AXRadioButton", "AXTabButton"),
    TabList => ("AXTabGroup", ""),
    TabPanel => ("AXGroup", "AXTabPanel"),
    MenuBar => ("AXMenuBar", ""),
    Menu => ("AXMenu", ""),
    MenuItem | MenuItemRadio | MenuItemCheckBox => ("AXMenuItem", ""),
    Toolbar => ("AXToolbar", ""),
    Tree => ("AXOutline", ""),
    TreeItem => ("AXRow", "AXOutlineRow"),
    Dialog => ("AXGroup", "AXDialog"),
    Alert => ("AXGroup", "AXApplicationAlert"),
    Status => ("AXGroup", "AXApplicationStatus"),
    Navigation => ("AXGroup", "AXLandmarkNavigation"),
    Main => ("AXGroup", "AXLandmarkMain"),
    Search => ("AXGroup", "AXLandmarkSearch"),
    Region => ("AXGroup", "AXLandmarkRegion"),
    Form => ("AXGroup", "AXLandmarkForm"),
    _ => ("AXGroup", ""),
  };
  serde::Serialize::serialize(&pair, serializer)
}

impl Tree {
  pub fn active(&self) -> bool {
    #[cfg(not(target_os = "macos"))]
    if !self.kit.client {
      return false;
    }
    self.enabled
  }

  // Sends a new snapshot to main, or gives the time to wait before the next one.
  pub fn update(
    &mut self,
    window: &renderer::Window,
    id: u64,
    page: Option<&Page>,
  ) -> Option<Duration> {
    #[cfg(target_os = "macos")]
    let scale = window.zoom();
    #[cfg(not(target_os = "macos"))]
    let scale = window.scale_factor();
    let rows = if self.active() {
      let page = page?;
      let state = &page.state;
      let key = (
        [
          page.doc.nodes.latest(),
          state.geometry.mirror.generation(),
          state.styles.epoch,
          state.interaction.accessibility_revision,
        ],
        state.interaction.focus,
        scale,
      );
      if self.last == Some(key) {
        return None;
      }
      // UI Automation never tells that its clients left, so changes wait while none listens.
      // SAFETY: a plain query.
      #[cfg(windows)]
      if !unsafe { windows::Win32::UI::Accessibility::UiaClientsAreListening() }.as_bool() {
        return Some(Duration::from_secs(1));
      }
      let now = Instant::now();
      if let (Some((.., focus, _)), Some(built)) = (self.last, self.built)
        && focus == key.1
        && now < built + GAP
      {
        return Some(built + GAP - now);
      }
      self.last = Some(key);
      self.built = Some(now);
      elements(page, scale)
    } else {
      self.last.take()?;
      Vec::new()
    };
    #[cfg(target_os = "macos")]
    let snapshot = if self.enabled {
      serde_json::to_vec(&rows).unwrap()
    } else {
      Vec::new()
    };
    #[cfg(not(target_os = "macos"))]
    let snapshot = self.kit.snapshot(rows);
    let pending = self.pending.get_or_insert_with(Default::default);
    if pending.lock().unwrap().replace(snapshot).is_some() {
      return None;
    }
    let pending = pending.clone();
    #[cfg(not(target_os = "linux"))]
    let control = window.control().clone();
    #[cfg(windows)]
    let _ = id;
    renderer::post_main(Box::new(move || {
      let snapshot = pending.lock().unwrap().take().unwrap();
      #[cfg(windows)]
      control.update_accessibility(snapshot);
      #[cfg(target_os = "linux")]
      super::main::update_accessibility(id, snapshot);
      #[cfg(target_os = "macos")]
      if let Ok(RawWindowHandle::AppKit(handle)) = control.raw_window_handle() {
        // SAFETY: the control retains the view on main. AppKit reads the bytes during the call.
        unsafe {
          omapp_ax_update(
            handle.ns_view.as_ptr(),
            id,
            snapshot.as_ptr(),
            snapshot.len(),
            action,
          )
        };
      }
    }));
    None
  }
}

fn elements(page: &Page, scale: f32) -> Vec<Element> {
  use Role::*;
  let (nodes, state) = (&page.doc.nodes, &page.state);
  let Some(styles) = &state.styles.computed else {
    return Vec::new();
  };
  let walk = &state.styles.walk;
  let order = walk.order();
  let mut ids = FxHashMap::default();
  let mut labels = FxHashMap::<_, Vec<usize>>::default();
  for &(id, _) in order {
    let node = &nodes[id as usize];
    if let Some(name) = node.attrs.get("id") {
      ids.entry(name.as_str()).or_insert(id as usize);
    }
    if node.tag == "label"
      && let Some(name) = node.attrs.get("for")
    {
      labels.entry(name.as_str()).or_default().push(id as usize);
    }
  }
  let attribute = |id: usize, key: &str| {
    nodes[id]
      .attrs
      .get(key)
      .or_else(|| state.interaction.aria.get(&id)?.get(key))
      .map(String::as_str)
  };
  let hidden = |id: usize| {
    attribute(id, "aria-hidden").is_some_and(|v| v.eq_ignore_ascii_case("true"))
      || styles
        .values
        .get(id)
        .is_some_and(|style| style.display() == Some(Display::None))
  };
  let text = |id: usize| {
    // A hidden element can still supply a label through aria-labelledby.
    let include_hidden = hidden(id);
    let start = walk.place(id).unwrap() as usize;
    let mut parts = Vec::new();
    let mut at = start;
    while at < start + walk.span(id) {
      let child = order[at].0 as usize;
      let node = &nodes[child];
      if matches!(node.tag.as_str(), "script" | "style" | "template")
        || !include_hidden && hidden(child)
      {
        at += walk.span(child);
        continue;
      }
      if node.tag == "#text" {
        parts.extend(node.text.split_whitespace());
      }
      at += 1;
    }
    parts.join(" ")
  };
  let mut elements = Vec::new();
  let mut at = 1;
  let mut memo = dom::SelectorCache::default();
  let mut named_end = 0;
  let mut disabled_end = 0;
  let mut parents = Vec::new();
  while at < order.len() {
    let (id, parent) = order[at];
    let id = id as usize;
    let node = &nodes[id];
    let attr = |key| attribute(id, key);
    let Some(style) = styles.values.get(id) else {
      at += 1;
      continue;
    };
    if state.styles.inert(id)
      || hidden(id)
      || matches!(node.tag.as_str(), "head" | "script" | "style" | "template")
      || node.native_control(style).is_some()
    {
      at += walk.span(id);
      continue;
    }
    let tag = node.tag.as_str();
    let kind = if tag == "input" {
      node.input_type().to_ascii_lowercase()
    } else {
      String::new()
    };
    let boolean = |key| match attr(key) {
      Some(v) if v.eq_ignore_ascii_case("true") => Some(true),
      Some(v) if v.eq_ignore_ascii_case("false") => Some(false),
      _ => None,
    };
    let end = at + walk.span(id);
    if boolean("aria-disabled") == Some(true) {
      disabled_end = disabled_end.max(end);
    }
    let disabled = at < disabled_end;
    let editor = !matches!(tag, "input" | "textarea")
      && attr("contenteditable").and_then(dom::editable_value) == Some(true);
    let multiline = tag == "textarea" || boolean("aria-multiline").unwrap_or(editor);
    let textbox = if multiline {
      MultilineTextInput
    } else {
      TextInput
    };
    let explicit = attr("role")
      .unwrap_or("")
      .split_ascii_whitespace()
      .find_map(|role| {
        Some(match role.to_ascii_lowercase().as_str() {
          "button" => Button,
          "link" => Link,
          "checkbox" => CheckBox,
          "switch" => Switch,
          "radio" => RadioButton,
          "radiogroup" => RadioGroup,
          "textbox" => textbox,
          "searchbox" => SearchInput,
          "combobox" if tag == "input" || editor => EditableComboBox,
          "combobox" => ComboBox,
          "img" => Image,
          "heading" => Heading,
          "group" => Group,
          "list" => List,
          "listitem" => ListItem,
          "listbox" => ListBox,
          "option" => ListBoxOption,
          "menu" => Menu,
          "menubar" => MenuBar,
          "menuitem" => MenuItem,
          "menuitemcheckbox" => MenuItemCheckBox,
          "menuitemradio" => MenuItemRadio,
          "tab" => Tab,
          "tablist" => TabList,
          "tabpanel" => TabPanel,
          "toolbar" => Toolbar,
          "tree" => Tree,
          "treeitem" => TreeItem,
          "dialog" => Dialog,
          "alert" => Alert,
          "status" => Status,
          "navigation" => Navigation,
          "main" => Main,
          "search" => Search,
          "region" => Region,
          "form" => Form,
          "presentation" | "none" => Unknown,
          _ => return None,
        })
      });
    let mut role = if node.password() {
      PasswordInput
    } else {
      explicit.unwrap_or_else(|| match tag {
        "button" | "summary" => Button,
        "a" if attr("href").is_some() => Link,
        "img" => Image,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Heading,
        "textarea" => MultilineTextInput,
        "input" => match kind.as_str() {
          "button" | "reset" | "submit" | "image" | "file" => Button,
          "checkbox" => CheckBox,
          "radio" => RadioButton,
          "search" => SearchInput,
          "hidden" | "range" | "color" => Unknown,
          _ => TextInput,
        },
        _ if editor => textbox,
        "nav" => Navigation,
        "main" => Main,
        "ul" | "ol" => List,
        "li" => ListItem,
        "dialog" => Dialog,
        _ if attr("aria-live").is_some() => Group,
        "#text" if at >= named_end => Label,
        _ => Unknown,
      })
    };
    at += 1;
    if role == Unknown || matches!(style.get(Prop::VISIBILITY), Some("hidden" | "collapse")) {
      continue;
    }
    let Some(bounds) = state.geometry.mirror.get(&id).or_else(|| {
      (tag == "#text")
        .then(|| state.geometry.mirror.get(&(parent as usize)))
        .flatten()
    }) else {
      continue;
    };
    if bounds[2] <= 0. || bounds[3] <= 0. {
      continue;
    }
    let field = matches!(
      role,
      TextInput | SearchInput | MultilineTextInput | EditableComboBox
    );
    // Only expose flat text offsets when they match the editor's textContent.
    let complex = field
      && editor
      && order[at..end].iter().any(|&(child, _)| {
        let child = child as usize;
        hidden(child)
          || state.styles.inert(child)
          || matches!(
            nodes[child].tag.as_str(),
            "input" | "textarea" | "button" | "select" | "script" | "style" | "template"
          )
          || attribute(child, "contenteditable").and_then(dom::editable_value) == Some(false)
          || styles
            .values
            .get(child)
            .is_some_and(|s| matches!(s.get(Prop::VISIBILITY), Some("hidden" | "collapse")))
      });
    if complex {
      role = Group;
    }
    let field = field && !complex;
    let container = matches!(
      role,
      Group
        | List
        | ListItem
        | ListBox
        | Menu
        | MenuBar
        | RadioGroup
        | TabList
        | TabPanel
        | Toolbar
        | Tree
        | TreeItem
        | Heading
        | Dialog
        | Status
        | Alert
        | Main
        | Search
        | Navigation
        | Region
        | Form
    );
    let referenced = |name| {
      attr(name)
        .unwrap_or("")
        .split_ascii_whitespace()
        .filter_map(|key| ids.get(key))
        .map(|&id| text(id))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
    };
    let mut label = referenced("aria-labelledby");
    if label.is_empty() {
      label = attr("aria-label").unwrap_or("").to_owned();
    }
    if label.is_empty() && matches!(tag, "input" | "textarea" | "button") {
      if let Some(found) = attr("id").and_then(|key| labels.get(key)) {
        label = found
          .iter()
          .map(|&id| text(id))
          .collect::<Vec<_>>()
          .join(" ");
      } else {
        let mut ancestor = parent as usize;
        while ancestor != 0 {
          if nodes[ancestor].tag == "label" {
            label = text(ancestor);
            break;
          }
          ancestor = walk.parent(ancestor).unwrap_or_default() as usize;
        }
      }
    }
    if label.is_empty() {
      label = match tag {
        "img" => attr("alt").unwrap_or("").to_owned(),
        "input" if kind == "image" => attr("alt").unwrap_or("").to_owned(),
        "input" if matches!(kind.as_str(), "button" | "submit" | "reset") => {
          node.button_label().to_owned()
        }
        "input" | "textarea" => String::new(),
        _ if field || container && !matches!(role, Heading | TreeItem) => String::new(),
        _ => text(id),
      };
    }
    if label.is_empty() {
      label = attr("title")
        .or_else(|| attr("placeholder"))
        .or_else(|| attr("aria-placeholder"))
        .unwrap_or("")
        .to_owned();
    }
    if label.is_empty() && matches!(role, Label | Image) {
      continue;
    }
    let mut description = referenced("aria-describedby");
    if description.is_empty() {
      description = attr("aria-description")
        .or_else(|| attr("title").filter(|&title| title != label))
        .unwrap_or("")
        .to_owned();
    }
    let checked = |key| match attr(key) {
      Some(v) if v.eq_ignore_ascii_case("mixed") => Some(2),
      _ => boolean(key).map(u8::from),
    };
    let toggled = match role {
      CheckBox | RadioButton | Switch | MenuItemCheckBox | MenuItemRadio => {
        Some(if kind == "checkbox" && node.state & INDETERMINATE != 0 {
          2
        } else if matches!(kind.as_str(), "checkbox" | "radio") {
          u8::from(node.checked())
        } else {
          checked("aria-checked").unwrap_or(0)
        })
      }
      Button => checked("aria-pressed"),
      _ => None,
    };
    let level = attr("aria-level")
      .and_then(|v| v.parse().ok())
      .filter(|&n| n > 0)
      .or_else(|| {
        (role == Heading).then(|| match tag.as_bytes() {
          [b'h', n @ b'1'..=b'6'] => (n - b'0') as usize,
          _ => 2,
        })
      });
    let focused = state.interaction.focus == Some(id);
    let mut selection = None;
    let value = if field {
      let mut range = [0, 0];
      let value = if editor {
        let mut value = String::new();
        let mut offset = 0;
        let mut selected = false;
        for &(child, _) in &order[at..end] {
          let child = child as usize;
          if focused && let Some(&[start, stop]) = state.interaction.selection.get(&child) {
            if !selected {
              range[0] = offset + start;
            }
            selected = true;
            range[1] = offset + stop;
          }
          if nodes[child].tag == "#text" {
            let part = &nodes[child].text;
            value.push_str(part);
            if focused {
              offset += part.encode_utf16().count();
            }
          }
        }
        value
      } else if matches!(tag, "input" | "textarea") {
        if focused && let Some(&current) = state.interaction.selection.get(&id) {
          range = current;
        }
        node
          .current_value()
          .map_or_else(|| page.doc.text(id), str::to_owned)
      } else {
        text(id)
      };
      if focused && state.interaction.backward {
        range.reverse();
      }
      selection = Some(range);
      Some(value)
    } else {
      None
    };
    let read_only = boolean("aria-readonly") == Some(true)
      || attr("readonly").is_some()
      || role == PasswordInput
      || field
        && !(editor
          || tag == "textarea"
          || matches!(
            kind.as_str(),
            "text" | "search" | "email" | "url" | "tel" | "number"
          ));
    let pressable = matches!(
      role,
      Button
        | Link
        | RadioButton
        | CheckBox
        | Switch
        | MenuItem
        | MenuItemCheckBox
        | MenuItemRadio
        | Tab
        | ListBoxOption
        | TreeItem
        | ComboBox
    );
    while parents.last().is_some_and(|&(stop, _)| stop < at) {
      parents.pop();
    }
    elements.push(Element {
      id,
      parent: parents.last().map(|&(_, index)| index),
      revision: nodes.revision(id),
      role,
      label,
      description,
      role_description: attr("aria-roledescription").map(str::to_owned),
      live: match attr("aria-live") {
        _ if boolean("aria-busy") == Some(true) => Some("off"),
        Some(v) if v.eq_ignore_ascii_case("off") => Some("off"),
        Some(v) if v.eq_ignore_ascii_case("assertive") => Some("assertive"),
        Some(v) if v.eq_ignore_ascii_case("polite") => Some("polite"),
        _ if role == Alert => Some("assertive"),
        _ if role == Status => Some("polite"),
        _ => None,
      },
      placeholder: attr("placeholder")
        .or_else(|| attr("aria-placeholder"))
        .map(str::to_owned),
      value,
      toggled,
      expanded: boolean("aria-expanded"),
      selected: boolean("aria-selected"),
      level,
      required: attr("required").is_some() || boolean("aria-required") == Some(true),
      read_only,
      invalid: attr("aria-invalid")
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("false"))
        .map(str::to_owned),
      selection,
      bounds: bounds.map(|n| n * scale),
      enabled: !disabled
        && !(matches!(tag, "input" | "textarea" | "button" | "select" | "option")
          && dom::disabled(&page.doc, id, &mut memo)),
      focused,
      focusable: pressable || field || role == PasswordInput || attr("tabindex").is_some(),
      pressable,
    });
    if container {
      parents.push((end, elements.len() - 1));
      if matches!(role, Heading | TreeItem) {
        named_end = named_end.max(end);
      }
    } else {
      at = end;
    }
  }
  if let Some(focus) = state.interaction.focus.filter(|&id| id < nodes.len())
    && let Some(&target) = attribute(focus, "aria-activedescendant").and_then(|key| ids.get(key))
    && let Some(start) = walk.place(focus)
    && walk
      .place(target)
      .is_some_and(|at| at > start && ((at - start) as usize) < walk.span(focus))
    && elements.iter().any(|row| row.id == target)
  {
    for row in &mut elements {
      row.focused = row.id == target;
    }
  }
  elements
}
