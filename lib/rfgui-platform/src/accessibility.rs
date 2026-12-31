//! Native windows share this projection. Only platform requests cross threads.
//! All UI reads and actions happen on the owning event loop.
use accesskit::{
    Action, ActionHandler, ActionRequest, ActivationHandler, Affine, DeactivationHandler, Node,
    NodeId, Rect, Role, TreeId, TreeInfo, TreeUpdate,
};
use rfgui::platform::AccessibilityRequest;
use rfgui::ui::AriaRole;
use rfgui::view::{SemanticAction, SemanticId, SemanticNode, SemanticTree};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

mod text;

const ROOT: NodeId = NodeId(0);

#[derive(Clone)]
pub(crate) struct Handler {
    wake: Arc<dyn Fn() + Send + Sync>,
    inbox: Arc<Mutex<Inbox>>,
}

#[derive(Default)]
struct Inbox {
    active: bool,
    reset: bool,
    requests: Vec<ActionRequest>,
}

impl Handler {
    fn reset(&self, active: bool) {
        *self.inbox.lock().unwrap() = Inbox {
            active,
            reset: true,
            requests: Vec::new(),
        };
        (self.wake)();
    }
}

impl ActivationHandler for Handler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.reset(true);
        None
    }
}

impl DeactivationHandler for Handler {
    fn deactivate_accessibility(&mut self) {
        self.reset(false);
    }
}

impl ActionHandler for Handler {
    fn do_action(&mut self, request: ActionRequest) {
        self.inbox.lock().unwrap().requests.push(request);
        (self.wake)();
    }
}

/// One window's side of the exchange with its native adapter.
pub(crate) struct Bridge {
    inbox: Arc<Mutex<Inbox>>,
    projection: Projection,
}

impl Bridge {
    /// `wake` asks the window for a frame, where the requests are handled.
    pub(crate) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> (Self, Handler) {
        let inbox = Arc::default();
        let handler = Handler {
            wake,
            inbox: Arc::clone(&inbox),
        };
        let bridge = Self {
            inbox,
            projection: Projection::default(),
        };
        (bridge, handler)
    }

    pub(crate) fn is_active(&self) -> bool {
        self.inbox.lock().unwrap().active
    }

    pub(crate) fn take_requests(&mut self) -> Vec<AccessibilityRequest> {
        let requests = self.receive();
        requests
            .into_iter()
            .filter_map(|request| self.projection.translate(request))
            .collect()
    }

    /// The change since the last call, for an adapter that has a listener.
    pub(crate) fn update(&mut self, tree: SemanticTree) -> TreeUpdate {
        // A listener that came during the frame needs the whole tree.
        if self.inbox.lock().unwrap().reset {
            self.receive();
        }
        self.projection.update(tree)
    }

    fn receive(&mut self) -> Vec<ActionRequest> {
        let mut inbox = self.inbox.lock().unwrap();
        if std::mem::take(&mut inbox.reset) {
            self.projection.reset();
        }
        std::mem::take(&mut inbox.requests)
    }
}

#[derive(Default)]
struct Projection {
    last: SemanticTree,
    ids: HashMap<SemanticId, NodeId>,
    targets: HashMap<NodeId, SemanticId>,
    runs: HashMap<NodeId, Vec<text::Run>>,
    next: u64,
    size: Option<(f32, f32, f32)>,
}

impl Projection {
    fn reset(&mut self) {
        // Never issue a retired platform ID for another node.
        *self = Self {
            next: self.next,
            ..Self::default()
        };
    }

    /// Name the target as the viewport knows it. Retired IDs have none.
    fn translate(&self, request: ActionRequest) -> Option<AccessibilityRequest> {
        if request.target_tree != TreeId::ROOT {
            return None;
        }
        let target = self.targets.get(&request.target_node)?;
        let action = match request.action {
            Action::Focus => SemanticAction::Focus,
            Action::Click => SemanticAction::Activate,
            Action::Increment => SemanticAction::Increment,
            Action::Decrement => SemanticAction::Decrement,
            Action::Expand => SemanticAction::Expand,
            Action::Collapse => SemanticAction::Collapse,
            Action::SetTextSelection => {
                let Some(accesskit::ActionData::SetTextSelection(selection)) = request.data else {
                    return None;
                };
                let runs = self.runs.get(&request.target_node)?;
                return Some(AccessibilityRequest::Select {
                    editor: self.last.get(target)?.clone(),
                    anchor: text::offset(runs, selection.anchor)?,
                    focus: text::offset(runs, selection.focus)?,
                });
            }
            _ => return None,
        };
        Some(AccessibilityRequest::Action {
            target: target.clone(),
            action,
        })
    }

    fn update(&mut self, tree: SemanticTree) -> TreeUpdate {
        let changes = tree.changes_since(&self.last);
        for removed in changes.removed {
            if let Some(id) = self.ids.remove(&removed) {
                self.targets.remove(&id);
                self.runs.remove(&id);
            }
        }
        for node in &changes.updated {
            if !self.ids.contains_key(&node.id) {
                self.next += 1;
                let id = NodeId(self.next);
                self.ids.insert(node.id.clone(), id);
                self.targets.insert(id, node.id.clone());
            }
        }
        let (w, h) = tree.logical_size();
        let size = (w, h, tree.scale_factor());
        let first = self.size.is_none();
        let mut nodes = Vec::new();
        if self.size != Some(size) || changes.roots.is_some() {
            let mut window = Node::new(Role::Window);
            window.set_transform(Affine::scale(size.2.into()));
            window.set_bounds(Rect::new(0., 0., w.into(), h.into()));
            for root in tree.roots() {
                window.push_child(self.ids[root]);
            }
            nodes.push((ROOT, window));
            self.size = Some(size);
        }
        for node in changes.updated {
            let id = self.ids[&node.id];
            let mut output = self.convert(node);
            if let Some(editor) = &node.editor
                && let Some(value) = &node.properties.value
                && matches!(
                    node.properties.role,
                    AriaRole::TextBox | AriaRole::SpinButton
                )
            {
                let runs = self.runs.entry(id).or_default();
                if self
                    .last
                    .get(&node.id)
                    .is_none_or(|old| old.properties.value != node.properties.value)
                {
                    *runs = text::encode(value, &mut self.next, &mut nodes);
                }
                text::attach(&mut output, runs, editor);
            } else {
                self.runs.remove(&id);
            }
            nodes.push((id, output));
        }
        let focus = tree.focused().map_or(ROOT, |id| self.ids[id]);
        self.last = tree;
        TreeUpdate {
            nodes,
            focus,
            tree_id: TreeId::ROOT,
            tree: first.then(|| TreeInfo::new(ROOT)),
        }
    }

    fn convert(&self, node: &SemanticNode) -> Node {
        let p = &node.properties;
        let role = match p.role {
            AriaRole::Button => Role::Button,
            AriaRole::Link => Role::Link,
            AriaRole::TextBox if node.editor.as_ref().is_some_and(|e| e.multiline) => {
                Role::MultilineTextInput
            }
            AriaRole::TextBox => Role::TextInput,
            AriaRole::Checkbox => Role::CheckBox,
            AriaRole::Radio => Role::RadioButton,
            AriaRole::RadioGroup => Role::RadioGroup,
            AriaRole::Slider => Role::Slider,
            AriaRole::Switch => Role::Switch,
            AriaRole::Menu => Role::Menu,
            AriaRole::MenuBar => Role::MenuBar,
            AriaRole::MenuItem => Role::MenuItem,
            AriaRole::Tab => Role::Tab,
            AriaRole::TabList => Role::TabList,
            AriaRole::TabPanel => Role::TabPanel,
            AriaRole::Dialog => Role::Dialog,
            AriaRole::Tooltip => Role::Tooltip,
            AriaRole::Image => Role::Image,
            AriaRole::Heading => Role::Heading,
            AriaRole::List => Role::List,
            AriaRole::ListItem => Role::ListItem,
            AriaRole::Group => Role::Group,
            AriaRole::Region => Role::Region,
            AriaRole::ProgressBar => Role::ProgressIndicator,
            AriaRole::Table => Role::Table,
            AriaRole::Row => Role::Row,
            AriaRole::Cell => Role::Cell,
            AriaRole::ColumnHeader => Role::ColumnHeader,
            AriaRole::StaticText => Role::Label,
            AriaRole::ComboBox => Role::ComboBox,
            AriaRole::ListBox => Role::ListBox,
            AriaRole::Option => Role::ListBoxOption,
            AriaRole::Tree => Role::Tree,
            AriaRole::TreeItem => Role::TreeItem,
            AriaRole::SpinButton => Role::SpinButton,
            // `Presentation` has nothing to say.
            _ => Role::GenericContainer,
        };
        let mut out = Node::new(role);
        if let Some(label) = &p.label {
            if role == Role::Label {
                out.set_value(label.as_str());
            } else {
                out.set_label(label.as_str());
            }
        }
        if let Some(description) = &p.description {
            out.set_description(description.as_str());
        }
        if let Some(value) = &p.value {
            out.set_value(value.as_str());
        }
        if matches!(
            role,
            Role::Slider | Role::SpinButton | Role::ProgressIndicator
        ) {
            let number =
                |s: &Option<String>| s.as_ref()?.parse::<f64>().ok().filter(|n| n.is_finite());
            if let Some(value) = number(&p.value) {
                out.set_numeric_value(value);
            }
            if let Some(min) = number(&p.min_value) {
                out.set_min_numeric_value(min);
            }
            if let Some(max) = number(&p.max_value) {
                out.set_max_numeric_value(max);
            }
        }
        if let Some(checked) = p.checked {
            out.set_toggled(checked.into());
        }
        if let Some(selected) = p.selected {
            if role == Role::Button {
                out.set_toggled(selected.into());
            } else {
                out.set_selected(selected);
            }
        }
        // AccessKit uses zero-based indices and puts the total on the container.
        if let Some(index) = p.position_in_set {
            out.set_position_in_set(index.saturating_sub(1));
        } else if let Some(size) = p.set_size {
            out.set_size_of_set(size);
        }
        if let Some(level) = p.level {
            out.set_level(level.saturating_sub(1));
        }
        if let Some(expanded) = p.expanded {
            out.set_expanded(expanded);
        }
        if node.disabled {
            out.set_disabled();
        }
        if node.modal {
            out.set_modal();
        }
        if node.editor.as_ref().is_some_and(|e| e.read_only) {
            out.set_read_only();
        }
        if let Some(active) = &node.active_descendant {
            out.set_active_descendant(self.ids[active]);
        }
        for id in &node.children {
            out.push_child(self.ids[id]);
        }
        let b = node.bounds;
        out.set_bounds(Rect::new(
            b.x.into(),
            b.y.into(),
            (b.x + b.width).into(),
            (b.y + b.height).into(),
        ));
        for action in &node.actions {
            out.add_action(match action {
                SemanticAction::Focus => Action::Focus,
                SemanticAction::Activate => Action::Click,
                SemanticAction::Increment => Action::Increment,
                SemanticAction::Decrement => Action::Decrement,
                SemanticAction::Expand => Action::Expand,
                SemanticAction::Collapse => Action::Collapse,
                _ => continue,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests;
