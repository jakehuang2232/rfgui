//! Interaction is an arena property. Event handlers can read it even while
//! the host itself is mutably borrowed to dispatch the event.
use super::{NodeArena, NodeKey};
use crate::ui::{NodeState, PropValue};

/// Local interaction properties before ancestor restrictions are applied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InteractionProperties {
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
}

pub(crate) fn is_interaction_prop(name: &str) -> bool {
    matches!(
        name,
        "focusable" | "tab_index" | "disabled" | "inert" | "auto_focus"
    )
}

impl InteractionProperties {
    fn accepts_focus(self, default: bool) -> bool {
        self.focusable
            .unwrap_or(default || self.tab_index.is_some())
    }

    pub(crate) fn apply(&mut self, name: &str, value: Option<&PropValue>) -> Result<(), String> {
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
    pub(crate) fn local_tab_index(&self) -> Option<i32> {
        self.interaction.accepts_focus(self.default_focusable)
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
        let mut props = node.interaction;
        for (name, value) in changed.iter().filter(|(name, _)| is_interaction_prop(name)) {
            props.apply(name, Some(value))?;
        }
        for name in removed.iter().filter(|name| is_interaction_prop(name)) {
            props.apply(name, None)?;
        }
        let old = node.interaction;
        if old.disabled != props.disabled || old.inert != props.inert
            || old.tab_index != props.tab_index || old.focusable != props.focusable {
            self.navigation_revision = self.navigation_revision.wrapping_add(1);
        }
        node.interaction = props;
        changed.retain(|(name, _)| !is_interaction_prop(name));
        removed.retain(|name| !is_interaction_prop(name));
        Ok(())
    }

    /// Effective interaction state. Visibility here means active in the
    /// logical tree. Scroll clipping must never exclude an offscreen control.
    pub(crate) fn interaction_state(&self, key: NodeKey) -> NodeState {
        let Some(node) = self.slots.get(key) else {
            return NodeState::default();
        };
        let props = node.interaction;
        let mut state = NodeState {
            visible: true,
            ..Default::default()
        };
        let mut current = node;
        loop {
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
        }
        state.focusable = state.interactive() && props.accepts_focus(node.default_focusable);
        state.tab_index = state.focusable.then_some(props.tab_index.unwrap_or(0));
        state
    }

    pub(crate) fn interactive(&self, key: NodeKey) -> bool {
        self.interaction_state(key).interactive()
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
            current = node.parent;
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
