//! On-demand accessibility projection. No work is scheduled on the render path.
//! The platform owns its previous snapshot and the mapping to its own IDs.
use super::*;
use crate::ui::{AriaRole, EventSource, NodeState, Rect, SemanticText, Semantics};
use crate::view::NodeArena;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A generational key scoped to one arena. Holding it keeps no UI nodes alive.
#[derive(Clone, Debug)]
pub struct SemanticId {
    arena: Arc<()>,
    key: NodeId,
    generation: u64,
}

impl PartialEq for SemanticId {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.generation == other.generation
            && Arc::ptr_eq(&self.arena, &other.arena)
    }
}
impl Eq for SemanticId {}
impl Hash for SemanticId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.arena).hash(state);
        self.key.hash(state);
        self.generation.hash(state);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SemanticAction {
    Focus,
    Activate,
    Increment,
    Decrement,
    /// Opens what is closed. Clicks the element, as [`Self::Activate`] does.
    Expand,
    /// Closes what is open. Clicks the element, as [`Self::Activate`] does.
    Collapse,
}

/// Selection endpoints are directional Unicode scalar indices into the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticEditor {
    pub read_only: bool,
    pub multiline: bool,
    pub anchor: usize,
    pub focus: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SemanticNode {
    pub id: SemanticId,
    pub properties: Semantics,
    pub children: Vec<SemanticId>,
    /// Logical viewport coordinates, including scroll offsets.
    pub bounds: Rect,
    pub disabled: bool,
    pub focusable: bool,
    pub focused: bool,
    pub modal: bool,
    pub active_descendant: Option<SemanticId>,
    pub editor: Option<SemanticEditor>,
    pub actions: Vec<SemanticAction>,
}

/// A forest in logical reading order. Only exposed nodes have IDs.
#[derive(Clone, Debug, Default)]
pub struct SemanticTree {
    nodes: Vec<SemanticNode>,
    positions: FxHashMap<NodeId, usize>,
    roots: Vec<SemanticId>,
    focused: Option<SemanticId>,
    logical_size: (f32, f32),
    scale_factor: f32,
}

/// Apply changes as a batch. Replace roots and focus only when changed.
/// Changed parents carry the full ordered list of child IDs.
#[derive(Debug)]
pub struct SemanticChanges<'a> {
    pub updated: Vec<&'a SemanticNode>,
    pub removed: Vec<SemanticId>,
    pub roots: Option<&'a [SemanticId]>,
    pub focused: Option<Option<&'a SemanticId>>,
}

impl SemanticChanges<'_> {
    pub fn is_empty(&self) -> bool {
        self.updated.is_empty()
            && self.removed.is_empty()
            && self.roots.is_none()
            && self.focused.is_none()
    }
}

impl SemanticTree {
    pub fn roots(&self) -> &[SemanticId] {
        &self.roots
    }

    pub fn focused(&self) -> Option<&SemanticId> {
        self.focused.as_ref()
    }

    /// The size of the viewport, in the coordinates of the bounds.
    pub fn logical_size(&self) -> (f32, f32) {
        self.logical_size
    }

    /// Physical pixels for each of those units.
    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    pub fn nodes(&self) -> &[SemanticNode] {
        &self.nodes
    }

    pub fn get(&self, id: &SemanticId) -> Option<&SemanticNode> {
        self.by_node_id(id.key).filter(|node| &node.id == id)
    }

    /// Resolve a local node ID from the viewport that produced this snapshot.
    pub fn by_node_id(&self, key: NodeId) -> Option<&SemanticNode> {
        self.nodes.get(*self.positions.get(&key)?)
    }

    pub fn changes_since(&self, previous: &Self) -> SemanticChanges<'_> {
        SemanticChanges {
            updated: self
                .nodes
                .iter()
                .filter(|node| previous.get(&node.id) != Some(*node))
                .collect(),
            removed: previous
                .nodes
                .iter()
                .filter(|node| self.get(&node.id).is_none())
                .map(|node| node.id.clone())
                .collect(),
            roots: (self.roots != previous.roots).then_some(self.roots()),
            focused: (self.focused != previous.focused).then_some(self.focused()),
        }
    }
}

fn names_from_contents(role: AriaRole) -> bool {
    use AriaRole::*;
    matches!(
        role,
        Button | Link | Checkbox | Radio | Switch | MenuItem | Tab | Heading | TreeItem | Option | ListItem
            | Cell | ColumnHeader
    )
}

impl Viewport {
    fn semantic_actions(&self, key: NodeId, state: NodeState) -> Vec<SemanticAction> {
        let mut actions = Vec::new();
        if !self.has_host_focus() || !state.interactive() {
            return actions;
        }
        if state.focusable {
            actions.push(SemanticAction::Focus);
        }
        let arena = &self.scene.node_arena;
        // An open menu captures the keyboard, and only its own items work then.
        let captured = (self.keyboard_capture_node_id()).is_none_or(|owner| {
            std::iter::successors(Some(key), |key| arena.input_parent(*key)).any(|key| key == owner)
        });
        if captured
            && self.input_state.pressed_pointer_buttons.is_empty()
            && self.input_state.keyboard_press.is_none()
            && !self.is_ime_composing()
            && let Some(node) = arena.get(key)
            && let Some(role) = node.semantic_role()
        {
            if node.element.supports_activation()
                && (node.interaction.keyboard_activation.is_some()
                    || matches!(
                        role,
                        AriaRole::Button
                            | AriaRole::Link
                            | AriaRole::Checkbox
                            | AriaRole::Radio
                            | AriaRole::Switch
                            | AriaRole::MenuItem
                            | AriaRole::Tab
                            | AriaRole::TreeItem
                            | AriaRole::Option
                            | AriaRole::ComboBox
                    ))
            {
                actions.push(SemanticAction::Activate);
                // Only the one that changes something: a click would undo the other.
                let expanded = (node.interaction.semantics.as_ref()).and_then(|own| own.expanded);
                actions.extend(expanded.map(|expanded| match expanded {
                    true => SemanticAction::Collapse,
                    false => SemanticAction::Expand,
                }));
            }
            if node.interaction.on_adjust.is_some()
                && matches!(role, AriaRole::Slider | AriaRole::SpinButton)
            {
                actions.extend([SemanticAction::Increment, SemanticAction::Decrement]);
            }
        }
        actions
    }

    /// Sample after layout. A platform gets this after each frame through
    /// [`Accessibility`](crate::platform::Accessibility) while it listens.
    pub fn semantic_tree(&self) -> SemanticTree {
        let arena = &self.scene.node_arena;
        let owner = arena.mutation_identity();
        let mut tree = SemanticTree {
            logical_size: self.logical_size(),
            scale_factor: self.scale_factor(),
            ..Default::default()
        };
        let menu = (self.keyboard_capture_node_id())
            .filter(|&key| arena.get(key).is_some_and(|n| n.semantic_role().is_some()));
        let focus = menu.or(self.focused_node_id());
        let mut stack: Vec<_> = arena.roots().iter().rev().copied().collect();
        let mut edges = Vec::new();
        let mut names = FxHashMap::<NodeId, String>::default();
        while let Some(key) = stack.pop() {
            let Some(node) = arena.get(key) else { continue };
            crate::ui::work_profile::count(|p| p.semantic_observations += 1);
            // A modal may live under a background container, and a detached
            // popup may physically precede its owner in the forest.
            let role = node.semantic_role();
            let content = node.element.semantic_text();
            if !matches!(content, Some(SemanticText::Editor { .. })) {
                stack.extend(node.children().iter().rev().copied());
            }
            let Some(role) = role else { continue };
            let state = arena.compute_interaction(key, true);
            if !state.visible || state.inert {
                continue;
            }
            let parent = semantic_parent(arena, key);
            let mut properties = node
                .interaction
                .semantics
                .as_deref()
                .cloned()
                .unwrap_or_else(|| Semantics::new(role));
            properties.role = role;
            let mut editor = None;
            match content {
                Some(SemanticText::Static(text)) => {
                    if role == AriaRole::StaticText
                        && node.interaction.semantics.is_none()
                        && node.local_tab_index().is_none()
                        && let Some(parent) = parent
                        && let Some(parent_role) = arena.get(parent).and_then(|p| p.semantic_role())
                    {
                        if names_from_contents(parent_role) {
                            let name = names.entry(parent).or_default();
                            if !name.is_empty() && !text.trim().is_empty() {
                                name.push(' ');
                            }
                            name.push_str(text.trim());
                            continue;
                        }
                        // The trigger's selected text is already exposed as its value.
                        if matches!(parent_role, AriaRole::ComboBox | AriaRole::Slider) {
                            continue;
                        }
                    }
                    properties.label.get_or_insert_with(|| text.to_owned());
                }
                Some(SemanticText::Editor {
                    value,
                    placeholder,
                    read_only,
                    multiline,
                    anchor,
                    focus,
                }) => {
                    if !placeholder.is_empty() {
                        properties
                            .label
                            .get_or_insert_with(|| placeholder.to_owned());
                    }
                    properties.value = Some(value.to_owned());
                    editor = Some(SemanticEditor {
                        read_only,
                        multiline,
                        anchor,
                        focus,
                    });
                }
                None => {}
            }
            let id = SemanticId {
                arena: owner.clone(),
                key,
                generation: node.semantic_generation,
            };
            let focused = focus == Some(key);
            if focused {
                tree.focused = Some(id.clone());
            }
            edges.push((parent, node.interaction.active_descendant));
            tree.positions.insert(key, tree.nodes.len());
            tree.nodes.push(SemanticNode {
                id,
                properties,
                children: Vec::new(),
                bounds: dispatch::event_bounds(arena, key, &node.element.box_model_snapshot()),
                disabled: state.disabled,
                focusable: state.focusable,
                focused,
                modal: node.interaction.modal,
                active_descendant: None,
                editor,
                actions: self.semantic_actions(key, state),
            });
        }
        for (index, (parent, active)) in edges.into_iter().enumerate() {
            let id = tree.nodes[index].id.clone();
            if let Some(&position) = parent.and_then(|key| tree.positions.get(&key)) {
                tree.nodes[position].children.push(id.clone());
            } else {
                tree.roots.push(id.clone());
            }
            if active && let Some(focus) = focus {
                let mut cursor = parent;
                while let Some(key) = cursor {
                    if key == focus {
                        if let Some(&position) = tree.positions.get(&key) {
                            tree.nodes[position].active_descendant = Some(id);
                        }
                        break;
                    }
                    cursor = semantic_parent(arena, key);
                }
            }
        }
        for (key, name) in names {
            if !name.is_empty()
                && let Some(&position) = tree.positions.get(&key)
            {
                tree.nodes[position].properties.label.get_or_insert(name);
            }
        }
        tree
    }

    fn live_semantic_target(&self, id: &SemanticId) -> bool {
        let arena = &self.scene.node_arena;
        Arc::ptr_eq(&id.arena, &arena.mutation_identity())
            && arena
                .get(id.key)
                .is_some_and(|node| node.semantic_generation == id.generation)
    }

    /// Set a directional selection only if this is still the focused editor
    /// and its text is identical to the snapshot used for the offsets.
    pub fn set_semantic_selection(
        &mut self,
        snapshot: &SemanticNode,
        anchor: usize,
        focus: usize,
    ) -> bool {
        let id = &snapshot.id;
        if !self.live_semantic_target(id)
            || self.active_input_target() != Some(id.key)
            || self.is_ime_composing()
            || self.keyboard_capture_node_id().is_some()
        {
            return false;
        }
        let arena = &self.scene.node_arena;
        {
            let Some(node) = arena.get(id.key) else {
                return false;
            };
            let Some(SemanticText::Editor { value, .. }) = node.element.semantic_text() else {
                return false;
            };
            if Some(value) != snapshot.properties.value.as_deref()
                || anchor.max(focus) > value.chars().count()
            {
                return false;
            }
        }
        self.select_text(id.key, |area| area.select_range(anchor, focus))
    }

    /// Resolve an adapter's action against live ownership and interaction
    /// state. A stale snapshot never overrides the current modal or focus.
    pub fn dispatch_semantic_action(&mut self, id: &SemanticId, action: SemanticAction) -> bool {
        let arena = &self.scene.node_arena;
        if !self.live_semantic_target(id)
            || !self
                .semantic_actions(id.key, arena.compute_interaction(id.key, true))
                .contains(&action)
        {
            return false;
        }
        match action {
            SemanticAction::Focus => {
                self.request_local_focus(Some(id.key), EventSource::Accessibility)
            }
            SemanticAction::Increment | SemanticAction::Decrement => {
                let Some(handler) = arena
                    .get(id.key)
                    .and_then(|n| n.interaction.on_adjust.clone())
                else {
                    return false;
                };
                let _batch = self.runtime.begin_batch();
                let ok = handler.call(if action == SemanticAction::Increment {
                    crate::ui::Adjustment::Increment
                } else {
                    crate::ui::Adjustment::Decrement
                });
                self.request_redraw();
                ok
            }
            SemanticAction::Activate | SemanticAction::Expand | SemanticAction::Collapse => {
                let mut meta = EventMeta::new(id.key);
                meta.set_source(EventSource::Accessibility);
                self.dispatch_activation_click(
                    id.key,
                    meta,
                    crate::ui::FocusReason::Programmatic,
                    Modifiers::empty(),
                    self.runtime.now(),
                )
            }
        }
    }
}

fn semantic_parent(arena: &NodeArena, key: NodeId) -> Option<NodeId> {
    let mut parent = arena.input_parent(key);
    while let Some(id) = parent {
        if arena.get(id)?.semantic_role().is_some() {
            return Some(id);
        }
        parent = arena.input_parent(id);
    }
    None
}

#[cfg(test)]
mod tests;
