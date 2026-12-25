//! Disjoint borrows for event dispatch.
//!
//! While an event bubbles, built-in element code mutates viewport state
//! through [`ViewportControl`] (which holds `&mut Viewport`), and handlers
//! read the node tree and per-node hover / focus state through
//! [`crate::ui::EventTarget`]. Both must be live at once, so the data the
//! handlers read is moved out of the viewport for the duration of the
//! dispatch: [`Viewport::dispatch_scope`] takes the node arena out of
//! `scene.node_arena` into a [`DispatchScene`] it owns and restores it when
//! the scope ends. The `&mut Viewport` inside the control and the shared
//! borrows of the scene therefore point at different objects, and the
//! borrow checker proves they never overlap.
//!
//! Handlers reach the scene through `EventMeta<'d>`, whose
//! lifetime is the scene borrow, so the borrow checker also proves that no
//! event, meta clone or target outlives the scope.

use std::cell::Cell;

use super::undo::OwnHistories;
use super::{Viewport, ViewportControl};
use crate::view::node_arena::{NodeArena, NodeKey};

/// Read-only view of the viewport that handlers see during one dispatch.
///
/// Owns the node arena while the dispatch runs. Hover cannot change during
/// a dispatch (no [`ViewportControl`] method writes it), so it is captured
/// once. Focus can change through [`ViewportControl::set_focus`], which
/// writes the new value both to the viewport and to [`Self::focused`], so
/// a handler that runs after the change already sees it.
pub(crate) struct DispatchScene {
    arena: NodeArena,
    hovered: Option<NodeKey>,
    pressed: Cell<Option<NodeKey>>,
    focused: Cell<Option<NodeKey>>,
    keyboard_modality: bool,
    undo: OwnHistories,
}

impl DispatchScene {
    pub(crate) fn arena(&self) -> &NodeArena {
        &self.arena
    }

    /// Whether a standard item that edits has something to do
    /// for this node.
    pub(crate) fn can_edit(&self, key: NodeKey, item: crate::ui::StandardItem) -> bool {
        super::menu::edits_node(&self.arena, &self.undo, key, item)
    }

    pub(crate) fn hovered_node_id(&self) -> Option<NodeKey> {
        self.hovered
    }

    pub(super) fn set_pressed(&self, target: Option<NodeKey>) {
        self.pressed.set(target);
    }

    pub(crate) fn is_pressed(&self, key: NodeKey) -> bool {
        self.pressed.get() == Some(key)
    }

    pub(super) fn set_focus(&self, target: Option<NodeKey>) {
        self.focused.set(target);
    }

    pub(crate) fn keyboard_modality(&self) -> bool {
        self.keyboard_modality
    }

    pub(crate) fn focused_node_id(&self) -> Option<NodeKey> {
        self.focused.get()
    }
}

/// Puts the arena back into the viewport when the scope ends, including
/// when a handler panics.
struct ArenaRestore<'v> {
    viewport: &'v mut Viewport,
    scene: DispatchScene,
}

impl Drop for ArenaRestore<'_> {
    fn drop(&mut self) {
        std::mem::swap(&mut self.viewport.scene.node_arena, &mut self.scene.arena);
    }
}

impl Viewport {
    /// Run one dispatch with the node arena moved out of the viewport.
    ///
    /// `f` receives the scene and a [`ViewportControl`] for element-side
    /// mutations. Events handed to handlers inside `f` take their meta from
    /// `EventMeta::in_scene`, which ties them to the scene's borrow, so
    /// nothing a handler derives from an event can outlive the scope.
    pub(crate) fn dispatch_scope<R>(
        &mut self,
        f: impl FnOnce(&DispatchScene, &mut ViewportControl<'_>) -> R,
    ) -> R {
        let scene = DispatchScene {
            arena: std::mem::take(&mut self.scene.node_arena),
            hovered: self.input_state.hovered_node_id,
            focused: Cell::new(self.focused_node_id()),
            keyboard_modality: self.input_modality() == crate::ui::InputModality::Keyboard,
            pressed: Cell::new(self.pressed_target()),
            undo: self.undo.own.clone(),
        };
        let mut restore = ArenaRestore {
            viewport: self,
            scene,
        };
        let ArenaRestore { viewport, scene } = &mut restore;
        let scene: &DispatchScene = scene;
        let mut control = ViewportControl::for_dispatch(viewport, scene);
        // `control` and the borrows of `scene` end here; dropping `restore`
        // then puts the arena back.
        f(scene, &mut control)
    }
}

#[cfg(test)]
mod tests;
