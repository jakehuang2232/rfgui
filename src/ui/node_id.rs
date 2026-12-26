//! Stable identifier for retained-tree nodes.
//!
//! Post arena-migration cleanup: `NodeId` is a type alias for
//! [`crate::view::node_arena::NodeKey`] (slotmap generational key). Event API
//! surfaces and dispatch internals use `NodeId` exclusively; the legacy u64
//! `stable_id` path survives only for cross-frame stable-id lookups (e.g.
//! `get_scroll_offset_by_id`).

use std::any::TypeId;
use std::fmt;
use std::marker::PhantomData;
use std::ops::Deref;

use crate::view::base_component::ElementTrait;
use crate::view::node_arena::NodeGuard;
use crate::view::viewport::DispatchScene;

/// Opaque id assigned by the viewport to each element in the retained tree.
///
/// Alias to [`crate::view::node_arena::NodeKey`]. `Copy + Hash + Eq`; the null
/// key (`NodeKey::default()`) marks "no target" / sentinel slots.
pub type NodeId = crate::view::node_arena::NodeKey;

/// Axis-aligned rectangle in viewport-space (logical pixels).
///
/// Dedicated event-layer geometry type so the retained-UI event API does
/// not leak the renderer's `BoxModelSnapshot` into handler code. Pure
/// data — methods go on [`EventTarget`] instead.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// `true` if `(px, py)` lies inside this rectangle (half-open on the
    /// far edges, matching most hit-test conventions).
    #[inline]
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.width && py >= self.y && py < self.y + self.height
    }
}

/// Observable per-node state a handler may want to read on any target in
/// the tree. Read-only mirror of the engine's own flags — flipping fields
/// here does nothing; go through the normal `EventCommand` / viewport APIs
/// to mutate state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NodeState {
    pub hovered: bool,
    pub focused: bool,
    /// Active focus needs an indicator (keyboard modality or a text input).
    pub focus_visible: bool,
    /// The active focus is this node or a logical descendant.
    pub focus_within: bool,
    pub pressed: bool,
    pub disabled: bool,
    pub visible: bool,
    /// The node or one of its ancestors excludes this subtree from input.
    pub inert: bool,
    /// Whether the node can currently receive focus.
    pub focusable: bool,
    /// Effective index. Negative values support direct focus only.
    pub tab_index: Option<i32>,
}

impl NodeState {
    /// Whether this node can receive input, independent of focusability.
    pub fn interactive(&self) -> bool {
        self.visible && !self.disabled && !self.inert
    }

    /// Whether this node participates in sequential focus navigation.
    pub fn tab_stop(&self) -> bool {
        self.focusable && self.tab_index.is_some_and(|index| index >= 0)
    }
}

/// Platform-neutral roles for hosts and the accessibility tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AriaRole {
    /// Decorative leaf. Focusable nodes always remain exposed.
    Presentation,
    StaticText,
    ComboBox,
    ListBox,
    Option,
    Tree,
    TreeItem,
    SpinButton,
    Button,
    Link,
    TextBox,
    Checkbox,
    Radio,
    /// Holds [`Radio`](Self::Radio)s, of which one is checked at a time.
    RadioGroup,
    Slider,
    Switch,
    Menu,
    MenuBar,
    /// [`checked`](super::Semantics::checked) tells one that is on or off.
    MenuItem,
    Tab,
    TabList,
    TabPanel,
    Dialog,
    Tooltip,
    Image,
    Heading,
    List,
    ListItem,
    Group,
    Region,
    /// How far work has come, as a number in
    /// [`value`](super::Semantics::value). Without one, nobody knows.
    ProgressBar,
    /// Holds [`Row`](Self::Row)s.
    Table,
    /// Holds [`Cell`](Self::Cell)s or [`ColumnHeader`](Self::ColumnHeader)s.
    Row,
    Cell,
    ColumnHeader,
}

/// Stable view of a node as an event target.
///
/// Carries id + bounds eagerly (hot-path reads stay cheap) plus an optional
/// dispatch scene for lazy tree / state queries (`parent`, `ancestors`,
/// `closest`, `contains`, `tag`, `state`, …). The scene comes from the
/// [`crate::ui::EventMeta`] that returned the target, so `'a` is bounded by
/// both the borrow of that meta and its dispatch lifetime: a target cannot
/// outlive the dispatch. Accessors fall back to safe defaults when no scene
/// is attached (synthetic events, test fixtures).
#[derive(Clone, Copy, Default)]
pub struct EventTarget<'a> {
    pub id: NodeId,
    /// Viewport-space bounds of the node at dispatch time.
    pub bounds: Rect,
    /// Bounds in the node's local space (origin at node's own top-left).
    /// `x` / `y` are typically zero; `width` / `height` match `bounds`.
    pub local_bounds: Rect,
    /// Node arena and hover / focus state of the running dispatch, used by
    /// lazy tree / state accessors. `None` for synthetic events / test
    /// fixtures — accessors return safe defaults in that case.
    pub(crate) scene: Option<&'a DispatchScene>,
}

impl<'a> EventTarget<'a> {
    /// Construct an `EventTarget` with id only; bounds default to zero and
    /// no dispatch scene is attached. Use when the dispatch site does not have
    /// box-model info yet (e.g. synthetic focus events).
    #[inline]
    pub const fn bare(id: NodeId) -> Self {
        Self {
            id,
            bounds: Rect::new(0.0, 0.0, 0.0, 0.0),
            local_bounds: Rect::new(0.0, 0.0, 0.0, 0.0),
            scene: None,
        }
    }

    /// Construct an `EventTarget` snapshot with id + bounds, no dispatch
    /// scene attached. Bubble / hit-test code builds these and passes them to
    /// `EventMeta::set_current_target`; the meta layer re-attaches the
    /// dispatch scene on every getter call.
    #[inline]
    pub const fn snapshot(id: NodeId, bounds: Rect, local_bounds: Rect) -> Self {
        Self {
            id,
            bounds,
            local_bounds,
            scene: None,
        }
    }

    // ---- Operations --------------------------------------------------------
    //
    // Carried out by the viewport once the event has been delivered. A target
    // without a scene has no viewport to act on and ignores them.

    crate::ui::node_command::node_operations!();

    fn send(&self, action: crate::ui::NodeAction) {
        if self.scene.is_some() {
            crate::ui::push_node_command(crate::ui::NodeCommand {
                target: crate::ui::CommandTarget::Id(self.id),
                action,
            });
        }
    }

    // ---- Lazy accessors ----------------------------------------------------
    //
    // All of these return a safe default when `scene` is `None` (synthetic
    // / test-fixture path) or when the node is no longer in the arena.

    /// Input parent. Owned popup roots lead to their modal, where bubbling stops.
    pub fn parent(&self) -> Option<EventTarget<'a>> {
        let scene = self.scene?;
        let parent_key = scene.arena().input_parent(self.id)?;
        Some(target_from_scene(scene, parent_key))
    }

    /// Ordered members of this roving group. A disabled, hidden or inert item
    /// yields None so its slot stays aligned with the control's row data.
    pub fn roving_items(
        &self,
    ) -> impl DoubleEndedIterator<Item = Option<NodeId>> + ExactSizeIterator + 'a {
        let arena = self.scene.map(|scene| scene.arena());
        let items = arena.map_or(&[][..], |arena| arena.roving_items(self.id));
        items
            .iter()
            .map(move |&id| arena?.compute_interaction(id, true).focusable.then_some(id))
    }

    /// Iterator over ancestors, starting with this target's direct parent
    /// and walking up to the root. Empty when no scene / no parents.
    pub fn ancestors(&self) -> AncestorIter<'a> {
        AncestorIter {
            scene: self.scene,
            next: self
                .scene
                .and_then(|scene| scene.arena().input_parent(self.id)),
        }
    }

    /// First ancestor (inclusive of `self`) for which `pred` returns `true`.
    pub fn closest<F>(&self, mut pred: F) -> Option<EventTarget<'a>>
    where
        F: FnMut(&EventTarget<'a>) -> bool,
    {
        let mut cur = Some(*self);
        while let Some(t) = cur {
            if pred(&t) {
                return Some(t);
            }
            cur = t.parent();
        }
        None
    }

    /// `true` if `other` is a descendant of (or equal to) this target.
    pub fn contains(&self, other: NodeId) -> bool {
        let Some(scene) = self.scene else {
            return false;
        };
        if self.id == other {
            return true;
        }
        let arena = scene.arena();
        let mut cur = arena.input_parent(other);
        while let Some(key) = cur {
            if key == self.id {
                return true;
            }
            cur = arena.input_parent(key);
        }
        false
    }

    /// [`TypeId`] of the concrete element type at this node. Use for
    /// cheap `Copy`/`Eq` identity checks and as the building block for
    /// [`Self::is`] / delegation patterns like
    /// `target.closest(|t| t.is::<Button>())`.
    ///
    /// Returns `None` for synthetic / detached targets (no scene attached
    /// or key no longer in arena).
    pub fn tag(&self) -> Option<TypeId> {
        let scene = self.scene?;
        let node = scene.arena().get(self.id)?;
        Some((*node.element).as_any().type_id())
    }

    /// Human-readable type name of the concrete element (e.g.
    /// `"rfgui::view::base_component::element::Element"`). Debug / tracing
    /// only — do **not** pattern-match on it (format is not stable across
    /// rustc versions). Prefer [`Self::tag`] / [`Self::is`] for comparisons.
    pub fn tag_name(&self) -> Option<&'static str> {
        let scene = self.scene?;
        let node = scene.arena().get(self.id)?;
        // Dispatches through the `ElementTypeName` vtable slot so we get
        // the concrete element type's name, not `"dyn ElementTrait"`.
        Some((*node.element).element_type_name())
    }

    /// True if the node's concrete element type is `T`. Equivalent to
    /// `self.tag() == Some(TypeId::of::<T>())` but reads better at the
    /// call site.
    ///
    /// ```ignore
    /// target.closest(|t| t.is::<Button>());
    /// ```
    #[inline]
    pub fn is<T: ElementTrait>(&self) -> bool {
        self.tag() == Some(TypeId::of::<T>())
    }

    /// Borrow the element as `&T` when the concrete type matches. Returns
    /// `None` on type mismatch / synthetic target / detached node.
    ///
    /// ```ignore
    /// if let Some(btn) = target.downcast::<Button>() {
    ///     if btn.disabled { return; }
    /// }
    /// ```
    ///
    /// The returned [`ElementRef`] holds a [`Ref`] into the arena slot
    /// and must not outlive the current handler invocation. Do not clone
    /// or store it — dropping it releases the borrow so other code can
    /// mutate the arena.
    pub fn downcast<T: ElementTrait>(&self) -> Option<ElementRef<'a, T>> {
        let scene = self.scene?;
        let guard = scene.arena().get(self.id)?;
        if (*guard.element).as_any().type_id() != TypeId::of::<T>() {
            return None;
        }
        Some(ElementRef {
            guard,
            _phantom: PhantomData,
        })
    }

    /// Borrow the element as a `&dyn ElementTrait` trait object. Useful
    /// when the specific type is not known but trait methods suffice.
    /// Returns `None` for synthetic / detached targets.
    pub fn element(&self) -> Option<ElementRef<'a, dyn ElementTrait>> {
        let scene = self.scene?;
        let guard = scene.arena().get(self.id)?;
        Some(ElementRef {
            guard,
            _phantom: PhantomData,
        })
    }

    /// The committed role, also available while the host handles an event.
    #[inline]
    pub fn role(&self) -> Option<AriaRole> {
        self.scene?.arena().get(self.id)?.semantic_role()
    }

    /// Read-only snapshot of the node's hover / focus / press / disabled
    /// / visibility state at the time of this call.
    pub fn state(&self) -> NodeState {
        let mut s = NodeState::default();
        if let Some(scene) = self.scene {
            s = scene.arena().focus_state(
                self.id,
                scene.focused_node_id(),
                scene.keyboard_modality(),
            );
            s.hovered = scene.hovered_node_id() == Some(self.id);
            s.pressed = scene.is_pressed(self.id);
        }
        s
    }

    /// How far the content of this node is scrolled, in logical pixels.
    pub fn scroll_offset(&self) -> (f32, f32) {
        self.scroll_extent().offset
    }

    /// The largest [`Self::scroll_offset`]. Zero along an axis that does not
    /// scroll.
    pub fn max_scroll_offset(&self) -> (f32, f32) {
        self.scroll_extent().max
    }

    fn scroll_extent(&self) -> crate::view::node_arena::ScrollExtent {
        self.scene
            .map(|scene| scene.arena().scroll_extent(self.id))
            .unwrap_or_default()
    }

    /// `true` if the node is marked disabled. Convenience over `state().disabled`.
    #[inline]
    pub fn disabled(&self) -> bool {
        self.state().disabled
    }

    /// 2D affine transform applied to the node (scale / rotation / skew),
    /// in the form `[a, b, c, d, e, f]` = `[[a, c, e], [b, d, f], [0, 0, 1]]`.
    /// `None` when no non-identity transform is recorded. Placeholder —
    /// returns `None` until layout exposes it.
    #[inline]
    pub fn transform(&self) -> Option<[f32; 6]> {
        None
    }

    /// Bounds in host-window (screen) coordinates. Currently aliases
    /// `bounds` — window offset plumbing lands when the host-window API
    /// exposes it. Always returns a finite rect (never `None`).
    #[inline]
    pub fn screen_bounds(&self) -> Rect {
        self.bounds
    }
}

impl fmt::Debug for EventTarget<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventTarget")
            .field("id", &self.id)
            .field("bounds", &self.bounds)
            .field("local_bounds", &self.local_bounds)
            .field("scene", &self.scene.map(|_| "&DispatchScene"))
            .finish()
    }
}

impl PartialEq for EventTarget<'_> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        // Ignore `scene` — it is scratch state for lazy lookups, not
        // part of a target's identity. Two targets pointing at the same
        // node with the same bounds are equal regardless of whether they
        // were taken from a live dispatch or a synthetic fixture.
        self.id == other.id
            && self.bounds == other.bounds
            && self.local_bounds == other.local_bounds
    }
}

/// Transient handle to a node's concrete element, returned by
/// [`EventTarget::downcast`] and [`EventTarget::element`].
///
/// Wraps a [`Ref`] into the arena slot; its lifetime is bound to the
/// `EventTarget` that produced it. Hold it only for the duration of a
/// handler — cloning into long-lived storage would keep the slot
/// immutably borrowed and eventually panic when the engine tries to
/// mutate it.
///
/// `Deref`s to either `T` ([`EventTarget::downcast::<T>`]) or
/// `dyn ElementTrait` ([`EventTarget::element`]).
pub struct ElementRef<'a, T: ?Sized> {
    guard: NodeGuard<'a>,
    _phantom: PhantomData<fn() -> *const T>,
}

impl<'a, T: ElementTrait> Deref for ElementRef<'a, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // `downcast` verifies the type before constructing — the downcast
        // here cannot fail. Expressed as `expect` rather than `unwrap`
        // for a clearer panic message in the impossible case.
        (*self.guard.element)
            .as_any()
            .downcast_ref::<T>()
            .expect("ElementRef<T> constructed without type check")
    }
}

impl<'a> Deref for ElementRef<'a, dyn ElementTrait> {
    type Target = dyn ElementTrait;
    fn deref(&self) -> &dyn ElementTrait {
        self.guard.element.as_ref()
    }
}

impl<'a, T: ?Sized> fmt::Debug for ElementRef<'a, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ElementRef")
            .field("ty", &std::any::type_name::<T>())
            .finish()
    }
}

/// Iterator over an [`EventTarget`]'s ancestor chain. See
/// [`EventTarget::ancestors`].
pub struct AncestorIter<'a> {
    scene: Option<&'a DispatchScene>,
    next: Option<NodeId>,
}

impl<'a> Iterator for AncestorIter<'a> {
    type Item = EventTarget<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let scene = self.scene?;
        let key = self.next?;
        let target = target_from_scene(scene, key);
        self.next = scene.arena().input_parent(key);
        Some(target)
    }
}

pub(super) fn target_from_scene(scene: &DispatchScene, key: NodeId) -> EventTarget<'_> {
    let arena = scene.arena();
    let (bounds, local_bounds) = arena
        .get(key)
        .map(|node_ref| {
            let snap = arena.box_model_in_viewport(key, node_ref.element.box_model_snapshot());
            (
                Rect::new(snap.x, snap.y, snap.width, snap.height),
                Rect::new(0.0, 0.0, snap.width, snap.height),
            )
        })
        .unwrap_or_default();
    EventTarget {
        id: key,
        bounds,
        local_bounds,
        scene: Some(scene),
    }
}

#[cfg(test)]
mod tests;
