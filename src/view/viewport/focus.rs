//! The viewport owns the focus transaction. Element callbacks see the requested
//! target immediately, but notifications run only after the arena is restored.
mod scopes;
use super::*;
use crate::ui::{EventSource, FocusReason, InputModality, NodeRef};
use crate::view::NodeArena;
use crate::view::base_component::TextArea;
use std::any::TypeId;

#[derive(Clone, Copy)]
struct Request {
    target: Option<NodeId>,
    reason: FocusReason,
    source: EventSource,
}

#[derive(Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Dispatching,
    Resetting,
}

#[derive(Default)]
enum HostFocus {
    #[default]
    Active,
    Suspended(Option<NodeId>),
}

#[derive(Default)]
pub(super) struct FocusManager {
    host: HostFocus,
    scopes: Vec<scopes::Scope>,
    modality: InputModality,
    pending_reveal: Option<NodeId>,
    /// Placement changed after this frame's layout and has to run again.
    pub(super) reveal_scrolled: bool,
    pub(super) text: text_input::TextInputState,
    pub(super) navigation: navigation::Navigation,
    notified: Option<NodeId>,
    // Coalesce commands before the next notification. A request with no target means blur.
    pending: Option<Request>,
    phase: Phase,
    capture: Option<NodeId>,
    initial_focus_closed: bool,
}

impl FocusManager {
    fn target(&self) -> Option<NodeId> {
        self.pending.map_or(self.notified, |request| request.target)
    }

    fn request(&mut self, arena: &NodeArena, target: Option<NodeId>, reason: FocusReason) -> bool {
        self.request_from(arena, target, reason, EventSource::Synthetic)
    }

    fn request_from(
        &mut self,
        arena: &NodeArena,
        target: Option<NodeId>,
        reason: FocusReason,
        source: EventSource,
    ) -> bool {
        if !matches!(self.host, HostFocus::Active)
            || self.phase == Phase::Resetting
            || target.is_some_and(|id| !arena.interaction_state(id).focusable)
        {
            return false;
        }
        if matches!(reason, FocusReason::Keyboard | FocusReason::Shortcut) {
            self.modality = InputModality::Keyboard;
        }
        self.initial_focus_closed = true;
        // A handler may explicitly preserve or clear the current target.
        // Keep that decision until pointer defaults have been resolved.
        self.pending = Some(Request {
            target,
            reason,
            source,
        });
        true
    }
}

impl ViewportControl<'_> {
    /// Raw IDs are local to the current viewport.
    pub fn set_focus(&mut self, node_id: Option<NodeId>) {
        self.set_focus_with_reason(node_id, FocusReason::Programmatic);
    }

    pub(crate) fn set_pointer_focus(&mut self, node_id: NodeId) {
        self.set_focus_with_reason(Some(node_id), FocusReason::Pointer);
    }

    fn set_focus_with_reason(&mut self, target: Option<NodeId>, reason: FocusReason) {
        if let Some(scene) = self.dispatch_scene {
            self.viewport.focus.request(scene.arena(), target, reason);
            scene.set_focus(self.viewport.focus.target());
        } else {
            self.viewport.change_focus(target, reason);
        }
    }
}

enum Notification {
    Focus,
    Blur,
}

impl Viewport {
    // Compatibility entry points must never emit notifications independently
    // of the focus owner, even for a currently mounted node.
    #[doc(hidden)]
    pub fn dispatch_focus_event(&mut self, target_id: NodeId) -> bool {
        self.request_local_focus(Some(target_id), EventSource::Synthetic)
    }

    #[doc(hidden)]
    pub fn dispatch_blur_event(&mut self, target_id: NodeId) -> bool {
        self.focused_node_id() == Some(target_id)
            && self.request_local_focus(None, EventSource::Synthetic)
    }

    fn notify_focus(
        &mut self,
        kind: Notification,
        target: NodeId,
        related: Option<NodeId>,
        reason: FocusReason,
        source: EventSource,
    ) {
        let _batch = self.runtime.begin_batch();
        if !self.scene.node_arena.contains_key(target) {
            return;
        }
        let mut meta = EventMeta::new(target);
        meta.set_related_target(related.map(crate::ui::EventTarget::bare));
        meta.set_source(source);
        let dispatched = self.dispatch_scope(|scene, control| {
            let meta = meta.in_scene(scene);
            match kind {
                Notification::Focus => dispatch::dispatch_focus_bubble(
                    scene.arena(),
                    target,
                    &mut FocusEvent { meta, reason },
                    control,
                ),
                Notification::Blur => dispatch::dispatch_blur_bubble(
                    scene.arena(),
                    target,
                    &mut BlurEvent { meta, reason },
                    control,
                ),
            }
        });
        self.apply_viewport_listener_actions(meta.take_viewport_listener_actions());
        if dispatched {
            self.request_redraw();
        }
    }

    /// Focus a host bound to this viewport. Returns false for an unbound,
    /// stale or foreign ref. A listener may redirect an accepted request.
    pub fn request_focus(&mut self, target: &NodeRef) -> bool {
        self.request_bound_focus(target, EventSource::Synthetic)
    }

    /// Route a host accessibility focus action through the ordinary transaction.
    /// The action is programmatic and preserves the last physical input modality.
    /// Only notifications for this request carry the accessibility source.
    pub fn request_accessibility_focus(&mut self, target: &NodeRef) -> bool {
        self.request_bound_focus(target, EventSource::Accessibility)
    }

    fn request_bound_focus(&mut self, target: &NodeRef, source: EventSource) -> bool {
        let Some(key) = self.scene.node_arena.resolve_node_ref(target) else {
            return false;
        };
        self.request_local_focus(Some(key), source)
    }

    pub(super) fn request_local_focus(
        &mut self,
        target: Option<NodeId>,
        source: EventSource,
    ) -> bool {
        let accepted = self.focus.request_from(
            &self.scene.node_arena,
            target,
            FocusReason::Programmatic,
            source,
        );
        self.sync_focus_dispatch();
        accepted
    }

    /// Compatibility API for live local IDs. Use request_focus for stored refs.
    pub fn set_focused_node_id(&mut self, target: Option<NodeId>) {
        self.request_local_focus(target, EventSource::Synthetic);
    }

    /// Last deliberate input for this viewport. Hover, synthetic focus and
    /// window activation leave the value unchanged.
    pub fn input_modality(&self) -> InputModality {
        self.focus.modality
    }

    pub(super) fn set_input_modality(&mut self, modality: InputModality) {
        self.focus.modality = modality;
    }

    fn sync_focus_paint(&mut self) {
        let target = self.focused_node_id();
        let keyboard = self.input_modality() == InputModality::Keyboard;
        if self.scene.node_arena.sync_focus_paint(target, keyboard) {
            self.request_redraw();
        }
    }

    /// Scroll a newly highlighted item without moving focus off its owner.
    pub(super) fn reveal_active_descendants(&mut self) {
        let pending = std::mem::take(&mut self.scene.node_arena.pending_descendants);
        // An open menu highlights items without having focus.
        let owner = self.keyboard_capture_node_id().or(self.focused_node_id());
        let Some(focused) = owner else {
            return;
        };
        let arena = &self.scene.node_arena;
        let mut changed = false;
        for key in pending {
            if !arena
                .get(key)
                .is_some_and(|node| node.interaction.active_descendant)
            {
                continue;
            }
            let mut parent = arena.input_parent(key);
            while let Some(id) = parent {
                if id == focused {
                    // A virtual window owns reveal by request serial. Mounting
                    // its active row while panning is not a reveal request.
                    if arena
                        .get(id)
                        .is_some_and(|n| n.element.suppress_active_reveal())
                    {
                        break;
                    }
                    if dispatch::scroll_into_view_impl(arena, &self.scene.ui_root_keys, key) {
                        changed = true;
                    }
                    break;
                }
                parent = arena.input_parent(id);
            }
        }
        if changed {
            self.focus.reveal_scrolled = true;
            self.frame.pointer_hover_resync_pending = true;
            self.request_redraw();
        }
    }

    /// Reveal exactly once per focus transfer. A mount before placement
    /// defers the request until layout has provided a usable box.
    pub(super) fn reveal_focus(&mut self) {
        let Some(key) = self.focus.pending_reveal else {
            return;
        };
        if self.focused_node_id() != Some(key) {
            self.focus.pending_reveal = None;
            return;
        }
        let arena = &self.scene.node_arena;
        let Some(bounds) = arena.get(key).map(|node| node.element.box_model_snapshot()) else {
            return;
        };
        if !(bounds.width > 0. && bounds.height > 0.) {
            return;
        }
        self.focus.pending_reveal = None;
        let mut rect = dispatch::event_bounds(arena, key, &bounds);
        let outset = arena.focus_ring_outset(key);
        rect.x -= outset;
        rect.y -= outset;
        rect.width += 2. * outset;
        rect.height += 2. * outset;
        if dispatch::scroll_rect_into_view_from(arena, key, rect, false, true) {
            self.focus.reveal_scrolled = true;
            self.frame.pointer_hover_resync_pending = true;
            self.sync_ime_geometry();
            self.request_redraw();
        }
    }

    /// Input in a text area moved its caret, and layout has now placed it.
    pub(super) fn reveal_caret(&mut self) {
        let Some(key) = self.focused_node_id() else {
            return;
        };
        let arena = &self.scene.node_arena;
        let asked = arena.get(key).is_some_and(|node| {
            (node.element.as_any().downcast_ref::<TextArea>())
                .is_some_and(|area| area.pending_ancestor_scroll)
        });
        if !asked {
            return;
        }
        // Nothing of the text area itself changes.
        let scrolled = arena.with_element_taken_ref_classified(key, |element, arena| {
            let area = element.as_any_mut().downcast_mut::<TextArea>();
            (
                area.is_some_and(|area| area.finish_reveal_caret(arena)),
                None,
            )
        });
        if scrolled == Some(true) {
            self.focus.reveal_scrolled = true;
            self.frame.pointer_hover_resync_pending = true;
            self.request_redraw();
        }
    }

    /// New headless viewports accept input until explicitly suspended.
    pub fn has_host_focus(&self) -> bool {
        matches!(self.focus.host, HostFocus::Active)
    }

    /// The remembered target, including while the window is inactive.
    pub fn logical_focus_node_id(&self) -> Option<NodeId> {
        match self.focus.host {
            HostFocus::Active => self.focus.target(),
            HostFocus::Suspended(saved) => saved,
        }
    }

    /// Suspend or resume this host. dispatch_app_event handles HostFocus
    /// automatically. Hosts without an App may call this directly.
    pub fn set_host_focus(&mut self, active: bool) {
        if active == self.has_host_focus() {
            return;
        }
        let _batch = self.runtime.begin_batch();
        self.runtime.host_state().focused.set(active);
        if active {
            let saved = self.logical_focus_node_id();
            self.focus.host = HostFocus::Active;
            if let Some(target) = saved {
                self.change_focus(Some(target), FocusReason::WindowActivation);
            }
            self.sync_interaction();
        } else {
            let saved = self.focus.notified.take();
            self.input_state.keyboard_press = None;
            self.focus.host = HostFocus::Suspended(saved);
            self.focus.pending = None;
            self.focus.capture = None;
            self.focus.phase = Phase::Resetting;
            if let Some(target) = saved {
                self.notify_focus(
                    Notification::Blur,
                    target,
                    None,
                    FocusReason::WindowDeactivation,
                    EventSource::Synthetic,
                );
            }
            self.focus.pending_reveal = None;
            self.sync_focus_paint();
            self.release_transient_input();
            // An occluded window may never receive the next frame. Drop
            // its caret deadline now while retaining unrelated animations.
            if saved.is_some() {
                self.update_animation_frame_schedule(crate::time::Instant::now());
            }
            self.focus.phase = Phase::Idle;
        }
    }

    /// Active keyboard focus. Suspended windows have no active target.
    pub fn focused_node_id(&self) -> Option<NodeId> {
        self.focus.target()
    }

    pub fn keyboard_capture_node_id(&self) -> Option<NodeId> {
        self.focus.capture
    }

    pub(super) fn set_keyboard_capture(&mut self, target: Option<NodeId>) {
        if self.has_host_focus()
            && self.focus.phase != Phase::Resetting
            && target.is_none_or(|key| self.scene.node_arena.interactive(key))
        {
            if target.is_some() {
                self.input_state.keyboard_press = None;
            }
            self.focus.capture = target;
        }
    }

    pub(super) fn queue_focus(&mut self, target: Option<NodeId>, reason: FocusReason) {
        self.focus.request(&self.scene.node_arena, target, reason);
    }

    pub(super) fn change_focus(&mut self, target: Option<NodeId>, reason: FocusReason) {
        self.queue_focus(target, reason);
        self.sync_focus_dispatch();
    }

    pub(super) fn reset_focus(&mut self) {
        self.input_state.keyboard_press = None;
        self.focus.phase = Phase::Resetting;
        self.forget_scope_openers();
        self.focus.capture = None;
        self.focus.pending = Some(Request {
            target: None,
            reason: FocusReason::Programmatic,
            source: EventSource::Synthetic,
        });
        if let Some(old) = self.focus.notified.take() {
            self.notify_focus(
                Notification::Blur,
                old,
                None,
                FocusReason::Programmatic,
                EventSource::Synthetic,
            );
        }
        if let HostFocus::Suspended(saved) = &mut self.focus.host {
            *saved = None;
        }
        self.focus.pending = None;
        self.focus.initial_focus_closed = true;
        self.focus.modality = InputModality::Unspecified;
        self.focus.pending_reveal = None;
        self.focus.phase = Phase::Idle;
        self.sync_focus_paint();
    }

    /// Snapshot for a local node. Missing keys have no interaction state.
    pub fn node_state(&self, key: NodeId) -> Option<crate::ui::NodeState> {
        let arena = &self.scene.node_arena;
        if !arena.contains_key(key) {
            return None;
        }
        let mut state = arena.focus_state(
            key,
            self.focused_node_id(),
            self.input_modality() == InputModality::Keyboard,
        );
        state.hovered = self.input_state.hovered_node_id == Some(key);
        state.pressed = self.pressed_target() == Some(key);
        Some(state)
    }

    pub(super) fn pressed_target(&self) -> Option<NodeId> {
        if let Some(press) = self.input_state.keyboard_press {
            return Some(press.target);
        }
        let click = self.input_state.pending_click?;
        self.is_pointer_button_pressed(click.button)
            .then_some(click.target_id)
    }

    pub(super) fn has_focus_request(&self) -> bool {
        self.focus.pending.is_some()
    }

    pub(super) fn close_initial_focus(&mut self) {
        self.focus.initial_focus_closed = true;
    }

    /// Resolve after registered hosts have selected their active children.
    pub(super) fn sync_interaction(&mut self) {
        self.scene.node_arena.refresh_roving();
        self.sync_modal_scopes(false);
        self.retire_invalid_contacts();
        self.input_state.keyboard_press = self
            .input_state
            .keyboard_press
            .filter(|press| self.activation_policy(press.target) == Some(press.policy));
        let arena = &mut self.scene.node_arena;
        if let HostFocus::Suspended(saved) = &mut self.focus.host {
            *saved = saved.filter(|&key| arena.interaction_state(key).focusable);
            return;
        }
        let allowed = |key: &NodeId| arena.interactive(*key);
        self.focus.capture = self.focus.capture.filter(allowed);
        let input = &mut self.input_state;
        input.pointer_capture_node_id = input.pointer_capture_node_id.filter(allowed);
        input.pending_click = input
            .pending_click
            .filter(|click| allowed(&click.target_id));
        if input
            .drag_state
            .as_ref()
            .is_some_and(|drag| !allowed(&drag.source_id))
        {
            self.cancel_active_drag();
        }
        let arena = &mut self.scene.node_arena;
        if self
            .focus
            .target()
            .is_some_and(|key| !arena.interaction_state(key).focusable)
        {
            self.focus.request(arena, None, FocusReason::Programmatic);
        }
        if std::mem::take(&mut arena.auto_focus_pending) && !self.focus.initial_focus_closed {
            self.focus.initial_focus_closed = true;
            if let Some(target) = arena.initial_focus() {
                self.focus
                    .request(arena, Some(target), FocusReason::Programmatic);
            }
        }
        self.sync_focus_dispatch();
    }

    pub(super) fn sync_focus_dispatch(&mut self) {
        if self.focus.phase != Phase::Idle {
            return;
        }
        if self.focus.pending.is_none() {
            self.sync_focus_paint();
            return;
        }
        let _batch = self.runtime.begin_batch();
        self.focus.phase = Phase::Dispatching;
        // The normal case requires no allocation. Only redirects can cycle.
        let mut redirects = FxHashSet::default();
        while let Some(request) = self.focus.pending {
            let old = self.focus.notified;
            if old == request.target {
                self.focus.pending = None;
                break;
            }
            self.input_state.keyboard_press = None;
            if let Some(previous) = old {
                // A blur handler can replace the pending destination. Do not
                // notify that destination until the handler has returned.
                self.notify_focus(
                    Notification::Blur,
                    previous,
                    request.target,
                    request.reason,
                    request.source,
                );
                self.end_text_input();
            }
            let next = self.focus.pending.take().expect("pending focus transition");
            self.focus.notified = next.target;
            self.focus.pending_reveal = next.target.filter(|_| {
                !matches!(
                    next.reason,
                    FocusReason::Pointer | FocusReason::WindowActivation | FocusReason::Restoration
                )
            });
            if let Some(target) = next.target {
                self.scene.node_arena.remember_roving(target);
                self.notify_focus(Notification::Focus, target, old, next.reason, next.source);
            }
            // The nodes told may have placed their content anew.
            self.focus.reveal_scrolled = true;
            if let Some(pending) = self.focus.pending
                && !redirects.insert((self.focus.notified, pending.target))
            {
                self.focus.pending = None;
                eprintln!(
                    "[focus] stopped a cyclic focus redirect at {:?}",
                    self.focus.notified
                );
                break;
            }
        }
        self.focus.phase = Phase::Idle;
        self.sync_focus_paint();
        self.reveal_focus();
    }
}

/// A removed node can only be restored to an unambiguous successor of the
/// same host type. A binding, when present, is stronger than a structural ID.
pub(super) struct FocusIdentity {
    host: TypeId,
    stable_id: u64,
    binding: Option<NodeRef>,
}

impl FocusIdentity {
    fn capture(arena: &NodeArena, key: NodeId) -> Option<Self> {
        let node = arena.get(key)?;
        let stable_id = node.element.stable_id();
        let binding = arena.node_ref(key).cloned();
        if let Some(handle) = &binding {
            if arena.resolve_node_ref(handle) != Some(key) {
                return None;
            }
        } else if arena.unique_stable_target(stable_id) != Some(key) {
            return None;
        }
        Some(FocusIdentity {
            host: node.element.as_any().type_id(),
            stable_id,
            binding,
        })
    }

    fn resolve(&self, arena: &NodeArena) -> Option<NodeId> {
        let key = match &self.binding {
            Some(handle) => arena.resolve_node_ref(handle)?,
            None => arena.unique_stable_target(self.stable_id)?,
        };
        let node = arena.get(key)?;
        (node.element.as_any().type_id() == self.host && node.element.stable_id() == self.stable_id)
            .then_some(key)
    }
}

impl Viewport {
    pub(super) fn input_target_ids(&self) -> Option<FocusIdentity> {
        FocusIdentity::capture(&self.scene.node_arena, self.logical_focus_node_id()?)
    }

    pub(super) fn fix_up_input_targets(&mut self, before: Option<FocusIdentity>) {
        let arena = &self.scene.node_arena;
        let mut lost_target = false;
        if self
            .logical_focus_node_id()
            .is_some_and(|key| !arena.contains_key(key))
        {
            // Revalidate scope membership against the newly committed
            // boundaries below, not against the previous frame's root.
            let restored = before
                .and_then(|identity| identity.resolve(arena))
                .filter(|&key| arena.compute_interaction(key, false).focusable);
            lost_target = restored.is_none();
            match &mut self.focus.host {
                HostFocus::Suspended(saved) => *saved = restored,
                HostFocus::Active => {
                    // A removed pending request does not detach a different,
                    // still-live notified editor or its IME session.
                    if self
                        .focus
                        .notified
                        .is_some_and(|key| !arena.contains_key(key))
                    {
                        self.focus.notified = None;
                        self.end_text_input();
                    }
                    self.focus.pending = Some(Request {
                        target: restored.or(self.focus.notified),
                        reason: FocusReason::Restoration,
                        source: EventSource::Synthetic,
                    });
                }
            }
        }
        self.scene.node_arena.refresh_roving();
        self.sync_modal_scopes(lost_target);
        self.retire_invalid_contacts();
        // A detached branch can outlive its owner when the last modal is
        // removed. Never send a transient Focus to that orphan on remount.
        if let Some(request) = &mut self.focus.pending {
            request.target = request
                .target
                .filter(|&id| self.scene.node_arena.interaction_state(id).focusable);
        }
        let live = |key: &NodeId| self.scene.node_arena.interactive(*key);
        self.focus.capture = self.focus.capture.filter(live);
        let input = &mut self.input_state;
        input.pointer_capture_node_id = input.pointer_capture_node_id.filter(live);
    }
}
