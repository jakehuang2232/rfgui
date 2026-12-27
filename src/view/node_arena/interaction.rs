//! Interaction is an arena property. Event handlers can read it even while
//! the host itself is mutably borrowed to dispatch the event.
use super::{NodeArena, NodeKey};
use crate::rare::initial_value;
use crate::ui::{FocusRing, NodeState, PropValue, SCOPE_PROP};

/// Local interaction properties before ancestor restrictions are applied.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InteractionProperties {
    pub shortcuts: Option<std::rc::Rc<crate::ui::ShortcutMap>>,
    /// What the scopes right around this node carry.
    pub scopes: Option<std::rc::Rc<crate::ui::ScopeValues>>,
    pub semantics: Option<std::rc::Rc<crate::ui::Semantics>>,
    pub on_gesture: Option<std::rc::Rc<crate::ui::GestureHandler>>,
    pub on_pointer_cancel: Option<std::rc::Rc<crate::ui::PointerCancelHandler>>,
    pub on_contact: Option<std::rc::Rc<crate::ui::ContactHandler>>,
    pub on_scroll: Option<std::rc::Rc<crate::ui::ScrollHandler>>,
    pub on_adjust: Option<std::rc::Rc<crate::ui::AdjustHandler>>,
    /// A modal boundary is independent of painting and popup stacking.
    pub modal: bool,
    /// Default keyboard action of this exact node.
    pub keyboard_activation: Option<crate::ui::KeyboardActivation>,
    pub roving: Option<crate::ui::RovingFocus>,
    pub active_descendant: bool,
    /// Explicit owner of a detached popup, resolved only in its own arena.
    pub scope_owner: Option<crate::ui::NodeRef>,
    /// Explicit false overrides both host defaults and a tab index.
    pub focusable: Option<bool>,
    /// A negative index permits direct focus but skips sequential navigation.
    pub tab_index: Option<i32>,
    /// Disable this control and its contents.
    pub disabled: bool,
    /// Exclude the subtree from interaction without changing its layout.
    pub inert: bool,
    /// Request initial focus on mount.
    pub auto_focus: bool,
    /// Keyboard focus uses a default ring unless overridden.
    pub focus_ring: Option<FocusRing>,
    /// Optional ring for focus anywhere in this subtree.
    pub focus_within_ring: Option<FocusRing>,
}

initial_value!(
    InteractionProperties,
    InteractionProperties {
        shortcuts: None,
        scopes: None,
        semantics: None,
        on_gesture: None,
        on_pointer_cancel: None,
        on_contact: None,
        on_scroll: None,
        on_adjust: None,
        modal: false,
        keyboard_activation: None,
        roving: None,
        active_descendant: false,
        scope_owner: None,
        focusable: None,
        tab_index: None,
        disabled: false,
        inert: false,
        auto_focus: false,
        focus_ring: None,
        focus_within_ring: None,
    }
);

pub(crate) fn is_interaction_prop(name: &str) -> bool {
    matches!(
        name,
        "semantics"
            | "shortcuts"
            | SCOPE_PROP
            | "on_gesture"
            | "on_pointer_cancel"
            | "on_contact"
            | "on_scroll"
            | "on_adjust"
            | "modal"
            | "keyboard_activation"
            | "roving"
            | "active_descendant"
            | "scope_owner"
            | "focusable"
            | "tab_index"
            | "disabled"
            | "inert"
            | "auto_focus"
            | "focus_ring"
            | "focus_within_ring"
    )
}

impl InteractionProperties {
    fn accepts_focus(&self, default: bool) -> bool {
        self.focusable
            .unwrap_or(default || self.tab_index.is_some())
    }

    pub(crate) fn apply(&mut self, name: &str, value: Option<&PropValue>) -> Result<(), String> {
        if name == "shortcuts" {
            self.shortcuts = value
                .cloned()
                .map(crate::ui::FromPropValue::from_prop_value)
                .transpose()?;
            return Ok(());
        }
        if name == SCOPE_PROP {
            self.scopes = value.map(crate::ui::ScopeValues::from_prop).transpose()?;
            return Ok(());
        }
        if name == "on_gesture" {
            self.on_gesture = value
                .cloned()
                .map(crate::ui::FromPropValue::from_prop_value)
                .transpose()?;
            return Ok(());
        }
        if name == "on_pointer_cancel" {
            self.on_pointer_cancel = value
                .cloned()
                .map(crate::ui::FromPropValue::from_prop_value)
                .transpose()?;
            return Ok(());
        }
        if name == "on_contact" {
            self.on_contact = value
                .cloned()
                .map(crate::ui::FromPropValue::from_prop_value)
                .transpose()?;
            return Ok(());
        }
        if name == "on_scroll" {
            self.on_scroll = value
                .cloned()
                .map(crate::ui::FromPropValue::from_prop_value)
                .transpose()?;
            return Ok(());
        }
        if name == "on_adjust" {
            self.on_adjust = value
                .cloned()
                .map(crate::ui::FromPropValue::from_prop_value)
                .transpose()?;
            return Ok(());
        }
        if name == "semantics" {
            self.semantics = value
                .cloned()
                .map(crate::ui::FromPropValue::from_prop_value)
                .transpose()?;
            return Ok(());
        }
        if name == "roving" {
            self.roving = value
                .cloned()
                .map(crate::ui::FromPropValue::from_prop_value)
                .transpose()?;
            return Ok(());
        }
        if name == "keyboard_activation" {
            self.keyboard_activation = value
                .cloned()
                .map(crate::ui::FromPropValue::from_prop_value)
                .transpose()?;
            return Ok(());
        }
        if name == "scope_owner" {
            self.scope_owner = value.map(super::node_ref_from_prop).transpose()?;
            return Ok(());
        }
        if matches!(name, "focus_ring" | "focus_within_ring") {
            let ring = match value {
                None => None,
                Some(PropValue::Shared(shared)) => Some(
                    *shared
                        .value()
                        .downcast_ref::<FocusRing>()
                        .ok_or_else(|| format!("{name} must be a FocusRing"))?,
                ),
                _ => return Err(format!("{name} must be a FocusRing")),
            };
            if name == "focus_ring" {
                self.focus_ring = ring;
            } else {
                self.focus_within_ring = ring;
            }
            return Ok(());
        }
        if name == "tab_index" {
            self.tab_index = match value {
                None => None,
                Some(PropValue::I64(n)) => {
                    Some(i32::try_from(*n).map_err(|_| "tab_index out of range")?)
                }
                _ => return Err("tab_index must be an integer".into()),
            };
            return Ok(());
        }
        let flag = match value {
            None => None,
            Some(PropValue::Bool(b)) => Some(*b),
            _ => return Err(format!("{name} must be a boolean")),
        };
        match name {
            "active_descendant" => self.active_descendant = flag.unwrap_or(false),
            "modal" => self.modal = flag.unwrap_or_default(),
            "focusable" => self.focusable = flag,
            "disabled" => self.disabled = flag.unwrap_or(false),
            "inert" => self.inert = flag.unwrap_or(false),
            "auto_focus" => self.auto_focus = flag.unwrap_or(false),
            _ => return Err(format!("unknown interaction property {name}")),
        }
        Ok(())
    }
}

impl super::Node {
    pub(crate) fn semantic_role(&self) -> Option<crate::ui::AriaRole> {
        use crate::ui::AriaRole;
        if let Some(props) = &self.interaction.semantics {
            if props.role == AriaRole::Presentation {
                return self.local_tab_index().map(|_| AriaRole::Group);
            }
            Some(props.role)
        } else if self.interaction.modal {
            Some(AriaRole::Dialog)
        } else if self.interaction.keyboard_activation.is_some() {
            Some(AriaRole::Button)
        } else {
            self.default_role
                .or_else(|| self.local_tab_index().map(|_| AriaRole::Group))
        }
    }

    pub(crate) fn local_tab_index(&self) -> Option<i32> {
        self.interaction
            .accepts_focus(self.default_focusable)
            .then_some(self.interaction.tab_index.unwrap_or(0))
    }
}

impl NodeArena {
    pub(crate) fn navigation_revision(&self) -> u64 {
        self.navigation_revision
    }

    pub(crate) fn apply_interaction_update(
        &mut self,
        key: NodeKey,
        changed: &mut Vec<(&'static str, PropValue)>,
        removed: &mut Vec<&'static str>,
    ) -> Result<(), String> {
        let node = self
            .slots
            .get_mut(key)
            .ok_or("missing interaction target")?;
        let mut props = InteractionProperties::clone(&node.interaction);
        let watched_scroll = props.on_scroll.is_some();
        for (name, value) in changed.iter().filter(|(name, _)| is_interaction_prop(name)) {
            props.apply(name, Some(value))?;
        }
        for name in removed.iter().filter(|name| is_interaction_prop(name)) {
            props.apply(name, None)?;
        }
        let old = &node.interaction;
        if old.active_descendant != props.active_descendant {
            if props.active_descendant {
                self.pending_descendants.push(key);
            } else {
                self.pending_descendants.retain(|&id| id != key);
            }
        }
        if old.roving != props.roving {
            self.roving.register(key, props.roving);
        }
        if old.modal != props.modal {
            self.modal_candidates.retain(|&candidate| candidate != key);
            if props.modal {
                self.modal_candidates.push(key);
            }
        }
        if old.scope_owner != props.scope_owner || old.modal != props.modal {
            self.focus_paint.observed = None;
        }
        if old.roving != props.roving
            || old.scope_owner != props.scope_owner
            || old.modal != props.modal
            || old.disabled != props.disabled
            || old.inert != props.inert
            || old.tab_index != props.tab_index
            || old.focusable != props.focusable
        {
            self.navigation_revision = self.navigation_revision.wrapping_add(1);
        }
        if old.focus_ring != props.focus_ring || old.focus_within_ring != props.focus_within_ring {
            self.focus_paint.observed = None;
        }
        // An Element can change from (for example) a button to a dialog
        // without the reconciler replacing its arena slot. Retire queued
        // accessibility actions even if the original role returns later.
        let role = node.semantic_role();
        let watches_scroll = props.on_scroll.is_some();
        node.interaction = props.into();
        if role != node.semantic_role() {
            node.semantic_generation += 1;
        }
        if watched_scroll != watches_scroll {
            self.watch_scroll(key, watches_scroll);
        }
        changed.retain(|(name, _)| !is_interaction_prop(name));
        removed.retain(|name| !is_interaction_prop(name));
        Ok(())
    }

    /// Effective interaction state. Visibility here means active in the
    /// logical tree. Scroll clipping must never exclude an offscreen control.
    pub(crate) fn interaction_state(&self, key: NodeKey) -> NodeState {
        let mut state = self.compute_interaction(key, true);
        if state.focusable
            && let Some(stop) = self.roving_stop(key)
        {
            state.tab_index = Some(if stop == key { 0 } else { -1 });
        }
        state
    }

    pub(crate) fn compute_interaction(&self, key: NodeKey, scoped: bool) -> NodeState {
        let Some(node) = self.slots.get(key) else {
            return NodeState::default();
        };
        let props = &node.interaction;
        let mut state = NodeState {
            visible: true,
            ..Default::default()
        };
        let mut current = node;
        let mut id = key;
        let mut boundary = None;
        loop {
            if scoped && boundary.is_none() {
                if current.interaction.modal {
                    boundary = Some(id);
                } else if let Some(owner) = &current.interaction.scope_owner {
                    boundary = self.resolve_node_ref(owner);
                    // A missing/foreign owner never grants access, even if
                    // no other dialog is currently mounted.
                    state.inert |= boundary.is_none();
                    if let Some(root) = boundary.filter(|&id| Some(id) == self.active_modal) {
                        let dialog = self.compute_interaction(root, false);
                        state.disabled |= dialog.disabled;
                        state.inert |= dialog.inert;
                        state.visible &= dialog.visible;
                    }
                }
            }
            state.disabled |= current.interaction.disabled;
            state.inert |= current.interaction.inert;
            if !current.active_in_parent
                || current
                    .element
                    .try_borrow()
                    .is_ok_and(|e| e.is_backface_culled())
            {
                state.visible = false;
            }
            let Some(parent) = current.parent else { break };
            let Some(owner) = self.slots.get(parent) else {
                return NodeState::default();
            };
            current = owner;
            id = parent;
        }
        if scoped && Some(id) != self.context_menu {
            state.inert |= boundary != self.active_modal;
        }
        state.focusable = state.interactive() && props.accepts_focus(node.default_focusable);
        state.tab_index = state.focusable.then_some(props.tab_index.unwrap_or(0));
        state
    }

    pub(crate) fn interactive(&self, key: NodeKey) -> bool {
        self.interaction_state(key).interactive()
    }

    /// The nearest value of `T` that a scope around `key` carries, and the
    /// node it is on.
    pub(crate) fn scope<T: 'static>(&self, key: NodeKey) -> Option<(NodeKey, &T)> {
        std::iter::successors(Some(key), |key| self.input_parent(*key)).find_map(|key| {
            let scopes = self.slots.get(key)?.interaction.scopes.as_ref()?;
            Some((key, scopes.get()?))
        })
    }

    pub(crate) fn text_input_host(&self, key: NodeKey) -> bool {
        self.slots.get(key).is_some_and(|node| node.text_input_host)
    }

    // Preserve root key listeners without sending edits to an unfocusable editor.
    pub(crate) fn keyboard_fallback(&self, key: NodeKey) -> bool {
        self.slots.get(key).is_some_and(|node| {
            let state = self.interaction_state(key);
            state.interactive() && (!node.default_focusable || state.focusable)
        })
    }

    pub(crate) fn focus_target(&self, key: NodeKey) -> Option<NodeKey> {
        let mut current = Some(key);
        while let Some(key) = current {
            let node = self.slots.get(key)?;
            if node.interaction.accepts_focus(node.default_focusable) {
                return self.interactive(key).then_some(key);
            }
            current = self.input_parent(key);
        }
        None
    }

    pub(crate) fn initial_focus(&self) -> Option<NodeKey> {
        let mut stack: Vec<_> = self.roots.iter().rev().copied().collect();
        while let Some(key) = stack.pop() {
            let Some(node) = self.slots.get(key) else {
                continue;
            };
            if node.interaction.auto_focus && self.interaction_state(key).focusable {
                return Some(key);
            }
            stack.extend(node.children.iter().rev().copied());
        }
        None
    }
}

/// Sparse paint projection. The viewport remains the sole focus authority.
/// Reparenting and authored ring changes can alter the path without a focus event.
#[derive(Default)]
pub(super) struct FocusPaint {
    pub(super) observed: Option<(Option<NodeKey>, bool, u64)>,
    rings: rustc_hash::FxHashMap<NodeKey, FocusRing>,
}

impl NodeArena {
    pub(crate) fn focus_state(
        &self,
        key: NodeKey,
        target: Option<NodeKey>,
        keyboard: bool,
    ) -> NodeState {
        let mut state = self.interaction_state(key);
        state.focused = target == Some(key);
        state.focus_visible = state.focused && self.show_focus_indicator(key, keyboard);
        let mut current = target;
        while let Some(id) = current {
            if id == key {
                state.focus_within = true;
                break;
            }
            current = self.input_parent(id);
        }
        state
    }

    fn show_focus_indicator(&self, key: NodeKey, keyboard: bool) -> bool {
        keyboard || self.slots.get(key).is_some_and(|node| node.text_input_host)
    }

    /// Text input can fill its entire box. Put the border immediately
    /// outside that box to leave room for the caret and IME underline.
    pub(crate) fn focus_ring_outset(&self, key: NodeKey) -> f32 {
        if self.slots.get(key).is_some_and(|node| node.text_input_host) {
            self.focus_ring(key)
                .map_or(0., |ring| f32::from(ring.width))
        } else {
            0.
        }
    }

    pub(crate) fn focus_ring(&self, key: NodeKey) -> Option<FocusRing> {
        self.focus_paint.rings.get(&key).copied()
    }

    pub(crate) fn sync_focus_paint(&mut self, target: Option<NodeKey>, keyboard: bool) -> bool {
        let observed = Some((target, keyboard, self.topology_clock()));
        if self.focus_paint.observed == observed {
            return false;
        }
        self.focus_paint.observed = observed;
        let mut next = rustc_hash::FxHashMap::default();
        let mut current = target;
        while let Some(key) = current {
            let Some(node) = self.slots.get(key) else {
                break;
            };
            let ring = if Some(key) == target && self.show_focus_indicator(key, keyboard) {
                Some(node.interaction.focus_ring.unwrap_or_default())
            } else {
                node.interaction.focus_within_ring
            };
            if let Some(ring) = ring
                && ring.width > 0
                && ring.color.to_rgba_u8()[3] != 0
            {
                next.insert(key, ring);
            }
            current = self.input_parent(key);
        }
        let old = std::mem::replace(&mut self.focus_paint.rings, next);
        let mut changed = false;
        for key in old.keys().chain(
            self.focus_paint
                .rings
                .keys()
                .filter(|key| !old.contains_key(key)),
        ) {
            if old.get(key) != self.focus_paint.rings.get(key) && self.contains_key(*key) {
                self.mark_dirty(*key, crate::view::base_component::DirtyFlags::PAINT);
                changed = true;
            }
        }
        changed
    }
}
