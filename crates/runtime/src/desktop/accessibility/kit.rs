use super::Element;
use crate::host::link::{Link, ToPage};
use accesskit::{
  Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, Invalid, Node, NodeId, Rect,
  Role, TextPosition, TextSelection, Toggled, TreeId, TreeInfo, TreeUpdate,
};
use rustc_hash::FxHashMap;
use serde_json::json;

const ROOT: NodeId = NodeId(0);

#[derive(Clone)]
pub(crate) struct Handler {
  pub window: u64,
  pub link: Link,
}

impl Handler {
  fn client(&self, on: bool) {
    self.link.page(ToPage::Window(
      self.window,
      json!({"args":["accessibilityClient", self.window, on]}),
    ));
    self.link.event(
      "accessibilityClient",
      self.window,
      Some(on.into()),
      "omapp:accessibility",
    );
  }
}

impl ActivationHandler for Handler {
  fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
    self.client(true);
    None
  }
}

#[cfg(target_os = "linux")]
impl accesskit::DeactivationHandler for Handler {
  fn deactivate_accessibility(&mut self) {
    self.client(false);
  }
}

impl ActionHandler for Handler {
  fn do_action(&mut self, request: ActionRequest) {
    if request.target_tree != TreeId::ROOT || request.target_node == ROOT {
      return;
    }
    let id = request.target_node.0;
    if id > u32::MAX as u64 {
      return;
    }
    let command = match (request.action, request.data) {
      (Action::Click, _) => json!(["press"]),
      (Action::Expand, _) => json!(["expand"]),
      (Action::Collapse, _) => json!(["collapse"]),
      (Action::Focus, _) => json!(["focus"]),
      (Action::SetValue, Some(ActionData::Value(text))) => json!(["set", text]),
      (Action::ReplaceSelectedText, Some(ActionData::Value(text))) => json!(["replace", text]),
      (Action::SetTextSelection, Some(ActionData::SetTextSelection(range))) => {
        let [a, b] = [range.anchor, range.focus];
        if [a, b]
          .iter()
          .any(|p| p.node.0 as u32 as u64 != id || p.node.0 >> 32 == 0)
        {
          return;
        }
        let offset = |p: TextPosition| [(p.node.0 >> 32) - 1, p.character_index as u64];
        json!(["select", offset(a), offset(b)])
      }
      _ => return,
    };
    self.link.page(ToPage::Window(
      self.window,
      json!({"args":["accessibilityAction", self.window, id, null, command]}),
    ));
  }
}

#[cfg(windows)]
impl std::fmt::Debug for Handler {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_tuple("Accessibility").field(&self.window).finish()
  }
}

#[cfg(windows)]
impl renderer::native::Accessibility for Handler {
  fn install(
    &self,
    hwnd: windows::Win32::Foundation::HWND,
  ) -> renderer::native::SubclassingAdapter {
    renderer::native::SubclassingAdapter::new(hwnd, self.clone(), self.clone())
  }
}

#[derive(Default)]
pub(crate) struct State {
  pub title: String,
  #[cfg(not(target_os = "macos"))]
  pub custom_title: bool,
  #[cfg(not(target_os = "macos"))]
  pub client: bool,
  pub revisions: FxHashMap<usize, u64>,
}

impl State {
  pub(super) fn snapshot(&mut self, rows: Vec<Element>) -> TreeUpdate {
    let mut root = Node::new(Role::Window);
    root.set_label(self.title.as_str());
    let mut nodes: Vec<(NodeId, Node)> = Vec::with_capacity(rows.len() + 1);
    let mut runs: Vec<(NodeId, Node)> = Vec::new();
    let mut focus = ROOT;
    self.revisions.clear();
    for row in rows {
      let id = NodeId(row.id as u64);
      let mut node = Node::new(row.role);
      if row.role == Role::Label {
        node.set_value(row.label);
      } else {
        node.set_label(row.label);
      }
      if !row.description.is_empty() {
        node.set_description(row.description);
      }
      if let Some(text) = row.role_description {
        node.set_role_description(text);
      }
      if let Some(live) = row.live {
        node.set_live(match live {
          "assertive" => accesskit::Live::Assertive,
          "polite" => accesskit::Live::Polite,
          _ => accesskit::Live::Off,
        });
      }
      if let Some(text) = row.placeholder {
        node.set_placeholder(text);
      }
      if let Some(level) = row.level {
        node.set_level(level);
      }
      if let Some(expanded) = row.expanded {
        node.set_expanded(expanded);
        if row.enabled && row.pressable {
          node.add_action(if expanded {
            Action::Collapse
          } else {
            Action::Expand
          });
        }
      }
      if let Some(selected) = row.selected {
        node.set_selected(selected);
      }
      if row.required {
        node.set_required();
      }
      if row.read_only {
        node.set_read_only();
      }
      if let Some(invalid) = row.invalid {
        node.set_invalid(match invalid.as_str() {
          "grammar" => Invalid::Grammar,
          "spelling" => Invalid::Spelling,
          _ => Invalid::True,
        });
      }
      if let Some(value) = row.toggled {
        node.set_toggled(match value {
          2 => Toggled::Mixed,
          1 => Toggled::True,
          _ => Toggled::False,
        });
      }
      let [x, y, w, h] = row.bounds.map(f64::from);
      let bounds = Rect::new(x, y, x + w, y + h);
      node.set_bounds(bounds);
      if !row.enabled {
        node.set_disabled();
        node.set_read_only();
      } else if row.focusable {
        self.revisions.insert(row.id, row.revision);
        node.add_action(Action::Focus);
        if row.pressable {
          node.add_action(Action::Click);
        }
        if row.selection.is_some() {
          node.add_action(Action::SetTextSelection);
          if !row.read_only {
            node.add_action(Action::SetValue);
            node.add_action(Action::ReplaceSelectedText);
          }
        }
      }
      if let Some(text) = row.value {
        if let Some(range) = row.selection {
          // The low bits identify the DOM node. Each run starts at a UTF-16 offset.
          let mut positions = range.map(|_| TextPosition {
            node: ROOT,
            character_index: 0,
          });
          let (mut start, mut rest, mut space) = (0, text.as_str(), true);
          let mut continued = false;
          loop {
            let run_id = NodeId(((start as u64 + 1) << 32) | id.0);
            let mut run = Node::new(Role::TextRun);
            if continued {
              let (prev_id, prev) = runs.last_mut().unwrap();
              prev.set_next_on_line(run_id);
              run.set_previous_on_line(*prev_id);
            }
            // Word starts are u8 character indices.
            let (mut lengths, mut words) = (Vec::new(), Vec::new());
            let (mut bytes, mut units) = (0, 0);
            for c in rest.chars().take(256) {
              if space && !c.is_whitespace() {
                words.push(lengths.len() as u8);
              }
              space = c.is_whitespace();
              lengths.push(c.len_utf8() as u8);
              bytes += c.len_utf8();
              units += c.len_utf16();
              if c == '\n' {
                break;
              }
            }
            let part = &rest[..bytes];
            for (pos, offset) in positions.iter_mut().zip(range) {
              if offset >= start {
                pos.node = run_id;
                pos.character_index = crate::dom::text::bullets(part, offset - start);
              }
            }
            run.set_value(part);
            run.set_bounds(bounds);
            run.set_character_lengths(lengths);
            run.set_word_starts(words);
            node.push_child(run_id);
            runs.push((run_id, run));
            start += units;
            rest = &rest[bytes..];
            continued = !part.ends_with('\n');
            if rest.is_empty() && continued {
              break;
            }
          }
          let [anchor, focus] = positions;
          node.set_text_selection(TextSelection { anchor, focus });
        }
        node.set_value(text);
      }
      if row.focused {
        focus = id;
      }
      if let Some(index) = row.parent {
        nodes[index].1.push_child(id);
      } else {
        root.push_child(id);
      }
      nodes.push((id, node));
    }
    nodes.extend(runs);
    nodes.push((ROOT, root));
    let mut tree = TreeInfo::new(ROOT);
    tree.toolkit_name = Some("omapp".into());
    TreeUpdate {
      nodes,
      tree: Some(tree),
      tree_id: TreeId::ROOT,
      focus,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn accessibility_tree_maps_controls_and_forgets_removed_actions() {
    let mut state = State {
      title: "Reader".into(),
      ..State::default()
    };
    let item = |id, role, value| Element {
      id,
      revision: 7,
      role,
      label: "Name".into(),
      value,
      bounds: [1., 2., 30., 40.],
      enabled: id != 4,
      pressable: id == 1 || id == 4,
      focusable: id != 3,
      toggled: (id == 1).then_some(2),
      selection: (id == 5).then_some([0, 0]),
      focused: id == 1,
      ..Default::default()
    };
    let update = state.snapshot(vec![
      item(1, Role::CheckBox, None),
      item(2, Role::PasswordInput, None),
      item(3, Role::Label, None),
      item(4, Role::Button, None),
      item(5, Role::TextInput, Some("Text".into())),
    ]);
    assert_eq!(update.focus, NodeId(1));
    let nodes = update.nodes;
    let root = &nodes.last().unwrap().1;
    assert_eq!(root.role(), Role::Window);
    assert_eq!(root.label(), Some("Reader"));
    assert_eq!(root.children().len(), 5);
    let check = &nodes[0].1;
    assert_eq!(check.toggled(), Some(Toggled::Mixed));
    assert_eq!(check.bounds(), Some(Rect::new(1., 2., 31., 42.)));
    assert!(check.supports_action(Action::Click));
    assert_eq!(nodes[1].1.role(), Role::PasswordInput);
    assert_eq!(nodes[1].1.value(), None);
    assert_eq!(nodes[2].1.value(), Some("Name"));
    assert!(nodes[3].1.is_disabled());
    assert!(!nodes[3].1.supports_action(Action::Click));
    assert_eq!(nodes[4].1.value(), Some("Text"));
    assert!(nodes[4].1.supports_action(Action::Focus));
    assert_eq!(state.revisions.get(&1), Some(&7));
    assert!(!state.revisions.contains_key(&4));
    let empty = state.snapshot(vec![]);
    assert_eq!(empty.focus, ROOT);
    assert!(empty.nodes[0].1.children().is_empty() && state.revisions.is_empty());
  }

  #[test]
  fn accessibility_text_runs_round_trip_utf16_offsets() {
    let mut state = State::default();
    let text = format!("a😀\n{}\n", "界".repeat(257));
    let rows = vec![
      Element {
        id: 1,
        role: Role::Group,
        ..Default::default()
      },
      Element {
        id: 2,
        parent: Some(0),
        role: Role::MultilineTextInput,
        enabled: true,
        focusable: true,
        focused: true,
        selection: Some([261, 3]),
        value: Some(text),
        description: "Help".into(),
        required: true,
        invalid: Some("spelling".into()),
        ..Default::default()
      },
      Element {
        id: 3,
        role: Role::TextInput,
        enabled: true,
        focusable: true,
        selection: Some([0, 0]),
        value: Some(String::new()),
        read_only: true,
        ..Default::default()
      },
    ];
    let nodes = state.snapshot(rows).nodes;
    assert_eq!(nodes[0].1.children(), &[NodeId(2)]);
    let edit = &nodes[1].1;
    assert!(edit.is_required());
    assert_eq!(edit.invalid(), Some(Invalid::Spelling));
    assert_eq!(edit.description(), Some("Help"));
    assert!(edit.supports_action(Action::SetValue));
    assert!(edit.supports_action(Action::ReplaceSelectedText));
    assert_eq!(edit.children().len(), 4);
    assert_eq!(nodes[3].1.character_lengths(), &[1, 4, 1]);
    assert_eq!(nodes[4].1.next_on_line(), Some(nodes[5].0));
    assert_eq!(nodes[5].1.previous_on_line(), Some(nodes[4].0));
    assert_eq!(nodes[6].1.value(), Some(""));
    assert!(nodes[2].1.supports_action(Action::SetTextSelection));
    assert!(!nodes[2].1.supports_action(Action::SetValue));
    assert_eq!(nodes[2].1.children().len(), 1);
    let link = Link::new();
    let mut handler = Handler {
      window: 11,
      link: link.clone(),
    };
    let selection = *edit.text_selection().unwrap();
    for target_node in [NodeId(2), NodeId(3)] {
      handler.do_action(ActionRequest {
        action: Action::SetTextSelection,
        target_tree: TreeId::ROOT,
        target_node,
        data: Some(ActionData::SetTextSelection(selection)),
      });
    }
    let messages = link.shared_queue().take();
    assert_eq!(messages.len(), 1);
    let ToPage::Window(_, command) = &messages[0] else {
      panic!("unexpected message")
    };
    assert_eq!(command["args"][4], json!(["select", [260, 1], [0, 2]]));
  }

  #[test]
  fn accessibility_clients_wake_only_the_requested_page() {
    let link = Link::new();
    let mut handler = Handler {
      window: 11,
      link: link.clone(),
    };
    assert!(handler.request_initial_tree().is_none());
    assert!(link.main_pending());
    for action in [Action::Focus, Action::Click, Action::Blur] {
      handler.do_action(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: NodeId(42),
        data: None,
      });
    }
    let messages: Vec<_> = link
      .shared_queue()
      .take()
      .into_iter()
      .map(|message| {
        let ToPage::Window(11, command) = message else {
          panic!("unexpected target")
        };
        command["args"].clone()
      })
      .collect();
    assert_eq!(
      messages,
      [
        json!(["accessibilityClient", 11, true]),
        json!(["accessibilityAction", 11, 42, null, ["focus"]]),
        json!(["accessibilityAction", 11, 42, null, ["press"]]),
      ]
    );
  }
}
