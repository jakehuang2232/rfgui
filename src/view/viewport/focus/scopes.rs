//! Modal activation follows mount order. Painting and ordinary popup
//! promotion never grant input access to a different scope.
use super::*;

pub(super) struct Scope {
    root: SavedTarget,
    opener: Option<SavedTarget>,
}

struct SavedTarget {
    key: NodeId,
    identity: Option<FocusIdentity>,
}

impl SavedTarget {
    fn capture(arena: &NodeArena, key: NodeId) -> Self {
        Self {
            key,
            identity: FocusIdentity::capture(arena, key),
        }
    }

    fn resolve(&self, arena: &NodeArena) -> Option<NodeId> {
        if arena.contains_key(self.key) {
            if let Some(binding) = self.identity.as_ref().and_then(|id| id.binding.as_ref()) {
                return arena
                    .resolve_node_ref(binding)
                    .filter(|&key| key == self.key);
            }
            Some(self.key)
        } else {
            self.identity.as_ref()?.resolve(arena)
        }
    }
}

impl Viewport {
    pub(super) fn forget_scope_openers(&mut self) {
        for scope in &mut self.focus.scopes {
            scope.opener = None;
        }
    }

    /// The currently active modal boundary, including when it has no stops.
    pub fn active_modal_node_id(&self) -> Option<NodeId> {
        self.scene.node_arena.active_modal()
    }

    fn modal_entry_target(&mut self) -> Option<NodeId> {
        let arena = &self.scene.node_arena;
        let root = arena.active_modal()?;
        arena
            .initial_focus()
            .or_else(|| self.focus.navigation.first_stop(arena))
            .or_else(|| arena.interaction_state(root).focusable.then_some(root))
    }

    /// Reconcile both incremental and cold commits before any pending focus
    /// notification. A lower layer removed out of order passes its opener on
    /// to the next survivor.
    pub(super) fn sync_modal_scopes(&mut self, lost_target: bool) {
        let arena = &mut self.scene.node_arena;
        let scopes = &mut self.focus.scopes;
        let unchanged = arena
            .live_modals()
            .eq(scopes.iter().map(|scope| scope.root.key));
        if unchanged && scopes.is_empty() {
            return;
        }
        let old_top = arena.active_modal();
        let mut next = None;
        let mut switched = false;
        if !unchanged {
            let live: Vec<_> = arena.live_modals().collect();
            let mut inherited = None;
            scopes.retain_mut(|scope| {
                if let Some(opener) = inherited.take() {
                    scope.opener = opener;
                }
                if let Some(root) = scope.root.resolve(arena).filter(|key| live.contains(key)) {
                    scope.root.key = root;
                    true
                } else {
                    inherited = Some(scope.opener.take());
                    false
                }
            });
            if let Some(opener) = inherited {
                switched = true;
                next = opener.and_then(|saved| saved.resolve(arena));
            }
            let current = match self.focus.host {
                HostFocus::Active => self.focus.pending.map_or(self.focus.notified, |p| p.target),
                HostFocus::Suspended(saved) => saved,
            };
            for root in live {
                if scopes.iter().any(|scope| scope.root.key == root) {
                    continue;
                }
                let opener = if switched { next } else { current };
                scopes.push(Scope {
                    root: SavedTarget::capture(arena, root),
                    opener: opener.map(|key| SavedTarget::capture(arena, key)),
                });
                switched = true;
                next = None;
            }
        }
        let top = scopes.last().map(|scope| scope.root.key);
        arena.set_active_modal(top);
        if switched || top != old_top {
            self.focus.capture = None;
            self.input_state.keyboard_press = None;
            self.input_state.pending_click = None;
            self.input_state.last_click = None;
            self.input_state.drag_state = None;
            self.pending_platform_requests.pending_drags.clear();
            self.pending_platform_requests.request_paste = false;
            self.input_state.pressed_pointer_buttons.clear();
            let position = self.pointer_position_viewport();
            self.clear_pointer_position_viewport();
            self.input_state.pointer_position_viewport = position;
            self.frame.pointer_hover_resync_pending = true;
        }
        let arena = &self.scene.node_arena;
        let allowed = |&id: &NodeId| arena.interaction_state(id).focusable;
        let current = self.logical_focus_node_id();
        if !switched && !lost_target && current.is_none_or(|id| allowed(&id)) {
            return;
        }
        let target = next.filter(allowed).or_else(|| self.modal_entry_target());
        match &mut self.focus.host {
            HostFocus::Suspended(saved) => *saved = target,
            HostFocus::Active => self.queue_focus(target, FocusReason::Programmatic),
        }
    }
}
