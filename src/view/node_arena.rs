//! Flat, index-based storage for the retained element tree.
//!
//! Approach C of the event-system architecture migration: elements live in
//! a `SlotMap` keyed by [`NodeKey`]. Parent/child wiring lives on the
//! per-slot [`Node`] wrapper rather than on `ElementTrait`, so custom
//! components stay focused on behaviour (layout / render / dispatch) and
//! don't have to know about arena plumbing.
//!
//! Why this exists:
//! - Dispatch needs `&Viewport` while a handler holds `&mut` to the
//!   current element. Nested ownership makes that impossible; an arena
//!   behind a shared reference does not.
//! - Handler APIs (`target.parent()`, `closest(pred)`, `data::<T>()`) need
//!   live access to other nodes — not a snapshot.
//! - Future features (a11y tree, devtools inspector, arbitrary
//!   cross-subtree queries) fall out naturally.

use rustc_hash::{FxHashMap, FxHashSet};
use slotmap::SlotMap;
use std::cell::{Cell, Ref, RefCell, RefMut};
use std::ops::Deref;
use std::sync::Arc;

mod child_watch;
mod interaction;
mod modal;
mod mutation_history;
mod roving;
mod scroll_extent;
mod scroll_watch;
pub(crate) use child_watch::{ChildWatch, LONG_LIST};
pub use interaction::InteractionProperties;
pub(crate) use interaction::is_interaction_prop;
mod node_ref_binding;
mod render_changes;
mod viewport_space;

pub(crate) use node_ref_binding::{NODE_REF_PROP, node_ref_from_prop};
pub(crate) use scroll_extent::ScrollExtent;

use crate::rare::Rare;
use crate::view::base_component::{DirtyFlags, ElementTrait, PlacementSkipFailureReason};

/// Placeholder element swapped into a slot while its real element is
/// being operated on outside the arena (see
/// [`NodeArena::with_element_taken`]). Exists only to keep slot
/// invariants intact during the take-process-commit dance; its methods
/// are minimal stubs and must not be invoked in normal flow.
pub struct Placeholder;

impl crate::view::base_component::Layoutable for Placeholder {
    fn measure(
        &mut self,
        _constraints: crate::view::base_component::LayoutConstraints,
        _arena: &mut NodeArena,
    ) {
    }
    fn place(
        &mut self,
        _placement: crate::view::base_component::LayoutPlacement,
        _arena: &mut NodeArena,
    ) {
    }
    fn measured_size(&self) -> (f32, f32) {
        (0.0, 0.0)
    }
    fn set_layout_width(&mut self, _width: f32) {}
    fn set_layout_height(&mut self, _height: f32) {}
}
impl crate::view::base_component::EventTarget for Placeholder {}
impl ElementTrait for Placeholder {
    fn stable_id(&self) -> u64 {
        0
    }
    fn box_model_snapshot(&self) -> crate::view::base_component::BoxModelSnapshot {
        crate::view::base_component::BoxModelSnapshot {
            node_id: 0,
            parent_id: None,
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            border_radius: 0.0,
            should_render: false,
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

slotmap::new_key_type! {
    /// Generational handle for an element stored in [`NodeArena`].
    ///
    /// Stable for the element's lifetime, invalidated on removal. Reused
    /// indices carry a bumped generation, so a stale handle read after
    /// removal returns `None` instead of aliasing a new element.
    pub struct NodeKey;
}

/// Tree-wiring wrapper around an element.
///
/// Owns the `Box<dyn ElementTrait>` plus the structural metadata
/// (parent / children) that was previously scattered across each element
/// type. Keeping wiring here means `ElementTrait` stays behaviour-only
/// and custom components don't grow boilerplate fields.
pub struct Node {
    element: RefCell<Box<dyn ElementTrait>>,
    mutation_revision: Cell<u64>,
    subtree_mutation_revision: Cell<u64>,
    /// `subtree_mutation_revision` leaving out [`NodeChange::Repaint`].
    subtree_property_revision: Cell<u64>,
    /// Last rigid move of this node's placed geometry with an ancestor
    /// (`NodeArena::note_translation`). Not a mutation: relative observations
    /// survive it.
    translation_revision: Cell<u64>,
    subtree_translation_revision: Cell<u64>,
    /// Last own move of this node or of a node below it
    /// (`NodeArena::note_move`), on the move clock. Not a mutation.
    subtree_move_revision: Cell<u64>,
    /// Revision certified by a complete observation of tracked hosts and
    /// coherent child/parent links. None also covers unknown/external hosts.
    dirty_observation_revision: Cell<Option<u64>>,
    /// Hover state observed for a coherent subtree of native hosts. The
    /// target is None when that subtree does not contain the hovered node.
    pub(crate) hover_observation: Cell<Option<(u64, Option<NodeKey>)>>,
    /// Only exact native dirty-clear implementations may skip clean hooks.
    pub(crate) native_dirty_clear_subtree: Cell<bool>,
    pending_render_changes: Cell<DirtyFlags>,
    /// Those recorded since the latest [`NodeArena::capture_render_changes`]
    /// that held this node; acknowledging that capture leaves them pending.
    render_changes_since_capture: Cell<DirtyFlags>,
    pub(crate) parent: Option<NodeKey>,
    pub(crate) children: Vec<NodeKey>,
    /// Which of many children a walk has to look at.
    pub(crate) child_watch: Option<Box<ChildWatch>>,
    /// Arena-owned local dirty bits for the node itself.
    ///
    /// This is scaffold for migrating invalidation ownership out of
    /// elements. The formal layout pass still reads
    /// `element.local_dirty_flags()` through
    /// [`NodeArena::refresh_subtree_dirty_cache`]; this field is only
    /// updated by the new arena invalidation APIs for now.
    pub(crate) arena_local_dirty: Cell<DirtyFlags>,
    /// Aggregate of `element.local_dirty_flags()` unioned with every
    /// descendant's flags, refreshed once per layout pass by
    /// [`NodeArena::refresh_subtree_dirty_cache`]. Lets the layout hot loops
    /// short-circuit what used to be an O(N²) subtree walk into an O(1)
    /// field read.
    ///
    /// Default is `DirtyFlags::ALL` so newly inserted nodes are always seen
    /// as dirty until the next pre-pass runs.
    pub(crate) cached_subtree_dirty: Cell<crate::view::base_component::DirtyFlags>,
    /// Aggregate placement-replay eligibility metadata for this subtree.
    ///
    /// This is Phase 5b scaffold. It is refreshed with the existing
    /// subtree-dirty pre-pass so observation can avoid recursively scanning
    /// candidate subtrees, but it is not a standalone skip truth: callers
    /// must still check dirty bits, placement keys, clip/anchor context, and
    /// runtime state guards where relevant.
    pub(crate) cached_placement_eligibility: Cell<PlacementEligibilityMetadata>,
    /// Whether any node of this subtree may act on an animation hook,
    /// refreshed with `cached_subtree_dirty`.
    cached_subtree_animates: Cell<bool>,
    /// Whether any node of this subtree renders at the root viewport,
    /// refreshed with `cached_subtree_dirty`.
    cached_subtree_defers: Cell<bool>,
    /// The `node_ref` prop of this node's host element, if any.
    node_ref: Option<crate::ui::NodeRef>,
    pub(crate) interaction: Rare<InteractionProperties>,
    pub(crate) semantic_generation: u64,
    default_role: Option<crate::ui::AriaRole>,
    default_focusable: bool,
    text_input_host: bool,
    // Ownership includes inactive resource slots. Track active child edges
    // here so input queries never scan siblings on their way to a root.
    active_in_parent: bool,
}

impl Node {
    pub fn new(element: Box<dyn ElementTrait>) -> Self {
        Self::with_parent(element, None)
    }

    pub fn with_parent(element: Box<dyn ElementTrait>, parent: Option<NodeKey>) -> Self {
        Self {
            semantic_generation: 0,
            default_role: element.default_role(),
            default_focusable: element.focusable_by_default(),
            text_input_host: element.is_text_input_host(),
            interaction: Rare::default(),
            element: RefCell::new(element),
            mutation_revision: Cell::new(0),
            subtree_mutation_revision: Cell::new(0),
            subtree_property_revision: Cell::new(0),
            translation_revision: Cell::new(0),
            subtree_translation_revision: Cell::new(0),
            subtree_move_revision: Cell::new(0),
            dirty_observation_revision: Cell::new(None),
            hover_observation: Cell::new(None),
            native_dirty_clear_subtree: Cell::new(false),
            pending_render_changes: Cell::new(DirtyFlags::ALL),
            render_changes_since_capture: Cell::new(DirtyFlags::NONE),
            parent,
            active_in_parent: parent.is_none(),
            children: Vec::new(),
            child_watch: None,
            arena_local_dirty: Cell::new(DirtyFlags::NONE),
            cached_subtree_dirty: Cell::new(crate::view::base_component::DirtyFlags::ALL),
            cached_placement_eligibility: Cell::new(PlacementEligibilityMetadata::unknown()),
            cached_subtree_animates: Cell::new(true),
            cached_subtree_defers: Cell::new(true),
            node_ref: None,
        }
    }

    pub fn parent(&self) -> Option<NodeKey> {
        self.parent
    }

    pub fn children(&self) -> &[NodeKey] {
        &self.children
    }

    fn borrow(&self) -> NodeGuard<'_> {
        NodeGuard {
            node: self,
            element: self.element.borrow(),
        }
    }

    fn borrow_mut(&self) -> NodeMutGuard<'_> {
        NodeMutGuard {
            node: self,
            element: self.element.borrow_mut(),
        }
    }

    fn try_borrow_mut(&self) -> Option<NodeMutGuard<'_>> {
        Some(NodeMutGuard {
            node: self,
            element: self.element.try_borrow_mut().ok()?,
        })
    }
}

pub struct NodeGuard<'a> {
    node: &'a Node,
    pub element: Ref<'a, Box<dyn ElementTrait>>,
}

impl Deref for NodeGuard<'_> {
    type Target = Node;

    fn deref(&self) -> &Self::Target {
        self.node
    }
}

pub struct NodeMutGuard<'a> {
    node: &'a Node,
    pub element: RefMut<'a, Box<dyn ElementTrait>>,
}

impl Deref for NodeMutGuard<'_> {
    type Target = Node;

    fn deref(&self) -> &Self::Target {
        self.node
    }
}

/// How exclusive access changed a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NodeChange {
    Mutation,
    /// The node's placed geometry moved rigidly with an ancestor and nothing
    /// else changed.
    Translation,
    /// The node's own placement changed, and with it at most its position
    /// relative to its layout frame, the matrix or origin of a transform it
    /// keeps, an opacity whose effect node stays, and the placed geometry of
    /// its subtree; nothing a recording of the node reads changed. Its
    /// descendants report their own changes.
    Move,
    /// A mutation of nothing but what the node draws of its own, such as the
    /// color of a text: its place, its children and the properties it has or
    /// hands down stayed.
    Repaint,
}

/// Cached subtree metadata for future placement replay eligibility checks.
///
/// This deliberately excludes placement-local dirty. Dirty state already has
/// a separate arena cache and must remain the first guard before this
/// metadata is consulted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacementEligibilityMetadata {
    pub contains_non_base_element: bool,
    pub contains_anchor_name: bool,
    pub contains_anchor_ref: bool,
    pub contains_absolute_descendant: bool,
    pub contains_runtime_layout_state: bool,
    /// True if the subtree contains any host that has not opted into the
    /// translation fast-path (`ElementTrait::translate_in_place`). A pure
    /// ancestor move can only be replayed as a cheap subtree translation
    /// when every node knows how to shift its own absolute geometry; an
    /// un-opted host forces the full re-place fallback. Independent of
    /// `first_blocker` so the existing placement-skip paths are unaffected.
    pub contains_non_translatable_host: bool,
}

impl Default for PlacementEligibilityMetadata {
    fn default() -> Self {
        Self::unknown()
    }
}

impl PlacementEligibilityMetadata {
    /// A fully transparent, translation-capable leaf: no placement-skip
    /// blockers and safe to shift via `translate_in_place`. Used by hosts
    /// that have opted into the translation fast-path (`Element`, `Text`,
    /// `Image`, `Svg`).
    pub(crate) const fn empty() -> Self {
        Self {
            contains_non_base_element: false,
            contains_anchor_name: false,
            contains_anchor_ref: false,
            contains_absolute_descendant: false,
            contains_runtime_layout_state: false,
            contains_non_translatable_host: false,
        }
    }

    /// A transparent leaf that has NOT opted into the translation
    /// fast-path: it contributes no placement-skip blocker (so stationary
    /// subtrees containing it can still skip) but forces the full re-place
    /// fallback for a moving ancestor. This is the `ElementTrait` default.
    pub(crate) const fn opaque_to_translation() -> Self {
        Self {
            contains_non_translatable_host: true,
            ..Self::empty()
        }
    }

    pub(crate) const fn unknown() -> Self {
        Self {
            contains_non_base_element: true,
            contains_anchor_name: false,
            contains_anchor_ref: false,
            contains_absolute_descendant: false,
            contains_runtime_layout_state: false,
            contains_non_translatable_host: true,
        }
    }

    /// A node that deliberately blocks placement-skip for its subtree
    /// (no anchor/absolute/runtime claim, just "do not skip me").
    pub const fn non_base_blocker() -> Self {
        Self {
            contains_non_base_element: true,
            contains_anchor_name: false,
            contains_anchor_ref: false,
            contains_absolute_descendant: false,
            contains_runtime_layout_state: false,
            contains_non_translatable_host: true,
        }
    }

    /// Whether a pure ancestor move over this subtree can be replayed as a
    /// cheap translation instead of a full re-place. Requires no
    /// placement-skip blocker AND every host opted into translation.
    pub(crate) fn is_translatable(self) -> bool {
        self.first_blocker().is_none() && !self.contains_non_translatable_host
    }

    fn union(self, rhs: Self) -> Self {
        Self {
            contains_non_base_element: self.contains_non_base_element
                || rhs.contains_non_base_element,
            contains_anchor_name: self.contains_anchor_name || rhs.contains_anchor_name,
            contains_anchor_ref: self.contains_anchor_ref || rhs.contains_anchor_ref,
            contains_absolute_descendant: self.contains_absolute_descendant
                || rhs.contains_absolute_descendant,
            contains_runtime_layout_state: self.contains_runtime_layout_state
                || rhs.contains_runtime_layout_state,
            contains_non_translatable_host: self.contains_non_translatable_host
                || rhs.contains_non_translatable_host,
        }
    }

    pub(crate) fn first_blocker(self) -> Option<PlacementSkipFailureReason> {
        if self.contains_anchor_name {
            return Some(PlacementSkipFailureReason::AnchorName);
        }
        if self.contains_anchor_ref {
            return Some(PlacementSkipFailureReason::AnchorRef);
        }
        if self.contains_absolute_descendant {
            return Some(PlacementSkipFailureReason::AbsoluteDescendant);
        }
        if self.contains_runtime_layout_state {
            return Some(PlacementSkipFailureReason::RuntimeState);
        }
        if self.contains_non_base_element {
            return Some(PlacementSkipFailureReason::NonBaseElement);
        }
        None
    }
}

impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Node")
            .field("parent", &self.parent)
            .field("children", &self.children)
            .finish_non_exhaustive()
    }
}

/// Owns all retained tree nodes.
#[derive(Default)]
pub struct NodeArena {
    slots: SlotMap<NodeKey, Node>,
    pub(crate) auto_focus_pending: bool,
    focus_paint: interaction::FocusPaint,
    modal_candidates: Vec<NodeKey>,
    roving: roving::Groups,
    pub(crate) pending_descendants: Vec<NodeKey>,
    active_modal: Option<NodeKey>,
    /// The context menu that the engine draws. It is above a modal, whichever
    /// element asked for it.
    context_menu: Option<NodeKey>,
    /// A root that only shows something. The pointer goes to what is behind.
    untouchable: Option<NodeKey>,
    mutation_clock: Cell<u64>,
    /// The mutation clock when the last layout pass finished.
    layout_clock: Cell<u64>,
    translation_clock: Cell<u64>,
    /// Advances whenever a parent or child edge changes or a node is removed.
    topology_clock: Cell<u64>,
    navigation_revision: u64,
    mutation_history: RefCell<mutation_history::MutationHistory>,
    /// Own moves ([`NodeChange::Move`]), kept apart from mutations: a move
    /// leaves every observation of what the node is, so only readers of
    /// spatial edges follow it.
    move_clock: Cell<u64>,
    move_history: RefCell<mutation_history::MutationHistory>,
    render_change_observation: RefCell<Option<render_changes::RenderChangeObservation>>,
    render_capture_serial: Cell<u64>,
    mutation_identity: Arc<()>,
    /// A node was removed since [`Self::take_nodes_removed`] was called last.
    nodes_removed: bool,
    /// Top-level nodes (one per RSX root). Kept here rather than on
    /// individual elements so the arena itself is enough to traverse.
    roots: Vec<NodeKey>,
    /// Secondary index: `ElementTrait::stable_id()` → `NodeKey`. Powers
    /// the Phase A React-alignment Fiber lookup (`patch_to_fiber_work`
    /// needs to translate `Patch` paths anchored on stable ids into
    /// arena keys without a full tree walk).
    ///
    /// Invariants:
    /// - Only non-zero stable_ids are indexed (Placeholder returns 0;
    ///   legacy stubs may also return 0 — indexing would collide).
    /// - Updated on `insert` / `insert_with_key` / `remove` /
    ///   `remove_subtree`. `with_element_taken` leaves the slot's
    ///   stable_id invariant (placeholder swap-back is transparent).
    /// - Callers that rebuild an element's identity in place should
    ///   refresh via [`Self::refresh_stable_id_index`].
    stable_id_index: FxHashMap<u64, NodeKey>,
    // Keep the original last-write-wins index for reconciliation. Focus
    // restoration also needs to know whether any displaced slots still live.
    shadowed_stable_ids: FxHashMap<u64, Vec<NodeKey>>,
    stable_id_index_revision: u64,
    /// Deterministic insertion-order list of hosts that explicitly opted into
    /// pre-layout sync or post-layout paint preparation. Each dispatch checks
    /// its own opt-in; paint-only producers never require a topology mutation.
    arena_sync_nodes: Vec<NodeKey>,
    /// Nesting depth for slots temporarily holding `Placeholder` during an
    /// element callback. Stable-id lookup may trust the wrapper index only for
    /// these explicitly tracked transient placeholders.
    taken_depths: RefCell<FxHashMap<NodeKey, u32>>,
    /// The scroll extent of the node taken last to be mutated in place, which
    /// is how handlers run.
    taken_scroll_extent: Cell<Option<(NodeKey, ScrollExtent)>>,
    scroll_watches: Vec<scroll_watch::ScrollWatch>,
    /// Physical pixels per logical pixel of the viewport laying the nodes
    /// out; `None` until one does.
    device_scale: Option<f32>,
    pub(crate) measure_run: crate::view::layout::measure::MeasureRun,
    /// Refs rebound away from a node during the current commit batch, checked
    /// by [`Self::report_node_ref_conflicts`] once the batch is applied.
    pending_node_ref_moves: Vec<(crate::ui::NodeRef, NodeKey)>,
    #[cfg(test)]
    node_ref_conflict_reports: usize,
    #[cfg(test)]
    pub(crate) dirty_repair_child_visits: Cell<usize>,
}

/// Mutation-scoped handle for recording arena-owned invalidation.
///
/// The context intentionally exposes only invalidation, not arbitrary arena
/// mutation. Callers that need structural edits should continue using the
/// existing arena APIs until their call sites are migrated deliberately.
pub struct InvalidationContext<'a> {
    arena: &'a mut NodeArena,
    key: NodeKey,
}

impl InvalidationContext<'_> {
    pub(crate) fn arena(&mut self) -> &mut NodeArena {
        self.arena
    }

    pub fn invalidate(&mut self, flags: DirtyFlags) {
        self.arena.mark_dirty(self.key, flags);
    }

    /// Clear only the arena-owned dirty shadow for this node.
    ///
    /// This does not clear `Element::local_dirty_flags()`; element-owned
    /// dirty state remains part of the cached subtree dirty union while the
    /// invalidation migration is in progress.
    pub fn clear_arena_dirty(&mut self, flags: DirtyFlags) {
        self.arena.clear_arena_dirty(self.key, flags);
    }
}

/// Read-side mutation-scoped handle for recording arena-owned invalidation.
pub struct RefInvalidationContext<'a> {
    arena: &'a NodeArena,
    key: NodeKey,
}

impl RefInvalidationContext<'_> {
    pub(crate) fn arena(&self) -> &NodeArena {
        self.arena
    }

    pub fn invalidate(&mut self, flags: DirtyFlags) {
        self.arena.mark_dirty(self.key, flags);
    }

    /// Clear only the arena-owned dirty shadow for this node.
    ///
    /// This does not clear `Element::local_dirty_flags()`; element-owned
    /// dirty state remains part of the cached subtree dirty union while the
    /// invalidation migration is in progress.
    pub fn clear_arena_dirty(&mut self, flags: DirtyFlags) {
        self.arena.clear_arena_dirty(self.key, flags);
    }
}

impl NodeArena {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Root node keys in insertion order. One entry per top-level RSX tree.
    pub fn roots(&self) -> &[NodeKey] {
        &self.roots
    }

    pub fn set_roots(&mut self, roots: Vec<NodeKey>) {
        if self.roots != roots {
            self.navigation_revision = self.navigation_revision.wrapping_add(1);
            self.roots = roots;
        }
    }

    pub fn push_root(&mut self, key: NodeKey) {
        self.navigation_revision = self.navigation_revision.wrapping_add(1);
        self.roots.push(key);
    }

    pub fn clear_roots(&mut self) {
        self.navigation_revision = self.navigation_revision.wrapping_add(1);
        self.roots.clear();
    }

    /// Insert a pre-built `Node`. Prefer [`Self::insert_with_key`] when the
    /// node's own storage needs to reference its key.
    pub fn insert(&mut self, mut node: Node) -> NodeKey {
        let sid = node.element.get_mut().stable_id();
        let requires_arena_sync = node.element.get_mut().requires_arena_sync()
            || node.element.get_mut().requires_paint_resource_preparation();
        self.auto_focus_pending |= node.interaction.auto_focus;
        let key = self.slots.insert(node);
        self.roving
            .register(key, self.slots[key].interaction.roving);
        if self.slots[key].interaction.active_descendant {
            self.pending_descendants.push(key);
        }
        if self.slots[key].interaction.modal {
            self.modal_candidates.push(key);
        }
        if self.slots[key].interaction.on_scroll.is_some() {
            self.watch_scroll(key, true);
        }
        self.render_change_observation.get_mut().take();
        if sid != 0 {
            if let Some(old) = self.stable_id_index.insert(sid, key) {
                self.shadowed_stable_ids.entry(sid).or_default().push(old);
            }
            self.stable_id_index_revision = self.stable_id_index_revision.saturating_add(1);
        }
        if requires_arena_sync {
            self.arena_sync_nodes.push(key);
        }
        key
    }

    /// Two-phase init: reserve a key, then let the closure build the node
    /// with that key already known. Useful when the element stores its own
    /// key (currently rare — `Node.parent/children` cover most uses).
    pub fn insert_with_key<F>(&mut self, f: F) -> NodeKey
    where
        F: FnOnce(NodeKey) -> Node,
    {
        let key = self.slots.insert_with_key(f);
        self.roving
            .register(key, self.slots[key].interaction.roving);
        if self.slots[key].interaction.active_descendant {
            self.pending_descendants.push(key);
        }
        if self.slots[key].interaction.modal {
            self.modal_candidates.push(key);
        }
        if self.slots[key].interaction.on_scroll.is_some() {
            self.watch_scroll(key, true);
        }
        self.auto_focus_pending |= self.slots[key].interaction.auto_focus;
        self.render_change_observation.get_mut().take();
        if let Some(node) = self.slots.get(key) {
            let element = node.element.borrow();
            let sid = element.stable_id();
            if sid != 0 {
                if let Some(old) = self.stable_id_index.insert(sid, key) {
                    self.shadowed_stable_ids.entry(sid).or_default().push(old);
                }
                self.stable_id_index_revision = self.stable_id_index_revision.saturating_add(1);
            }
            if element.requires_arena_sync() || element.requires_paint_resource_preparation() {
                self.arena_sync_nodes.push(key);
            }
        }
        key
    }

    /// Remove an element and its `Node` wrapper. Does **not** cascade to
    /// children — callers must walk the subtree (use
    /// [`Self::remove_subtree`] for recursive removal).
    pub fn remove(&mut self, key: NodeKey) -> Option<Node> {
        self.note_topology_change(key);
        let node = self.slots.remove(key)?;
        self.nodes_removed = true;
        self.pending_descendants.retain(|&id| id != key);
        self.arena_sync_nodes.retain(|&candidate| candidate != key);
        let index_len = self.stable_id_index.len();
        self.stable_id_index
            .retain(|_, indexed_key| *indexed_key != key);
        if self.stable_id_index.len() != index_len {
            self.stable_id_index_revision = self.stable_id_index_revision.saturating_add(1);
        }
        self.prune_shadowed_ids();
        Some(node)
    }

    /// Recursively remove `key` and all descendants. Returns the number of
    /// nodes actually removed.
    pub fn remove_subtree(&mut self, key: NodeKey) -> usize {
        self.remove_subtrees(&[key])
    }

    /// [`Self::remove_subtree`] for several keys. It looks through the whole
    /// arena once, however many keys there are.
    pub(crate) fn remove_subtrees(&mut self, keys: &[NodeKey]) -> usize {
        if keys.is_empty() {
            return 0;
        }
        // `Node.children` is the active layout/render edge list, not the
        // complete ownership graph: inactive Image/Svg side slots deliberately
        // stay outside it. Build the ownership adjacency from `Node.parent`
        // once so removing a host also removes every detached side-slot tree.
        let mut owned_children: FxHashMap<NodeKey, Vec<NodeKey>> = FxHashMap::default();
        for (node_key, node) in self.slots.iter() {
            if let Some(parent) = node.parent {
                owned_children.entry(parent).or_default().push(node_key);
            }
        }

        // Collect keys depth-first before removing so we do not walk while
        // mutating the SlotMap.
        let mut to_remove = Vec::new();
        for &key in keys {
            Self::collect_owned_subtree_keys(key, &owned_children, &mut to_remove);
        }
        let removed_keys: FxHashSet<NodeKey> = to_remove.iter().copied().collect();

        // Keep the surviving topology coherent even when callers invoke this
        // low-level API directly rather than detaching through renderer_adapter.
        self.roots.retain(|root| !removed_keys.contains(root));
        let mut detached_parents = FxHashSet::default();
        for &key in keys {
            if let Some(parent) = self.parent_of(key)
                && !removed_keys.contains(&parent)
                && detached_parents.insert(parent)
            {
                let mut siblings = self.children_of(parent);
                siblings.retain(|child| !removed_keys.contains(child));
                self.set_children(parent, siblings);
            }
        }

        let index_len = self.stable_id_index.len();
        self.stable_id_index
            .retain(|_, indexed_key| !removed_keys.contains(indexed_key));
        if self.stable_id_index.len() != index_len {
            self.stable_id_index_revision = self.stable_id_index_revision.saturating_add(1);
        }
        self.pending_descendants
            .retain(|id| !removed_keys.contains(id));
        let mut removed = 0;
        for k in to_remove {
            self.note_topology_change(k);
            if self.slots.remove(k).is_some() {
                removed += 1;
            }
        }
        self.arena_sync_nodes
            .retain(|candidate| self.slots.contains_key(*candidate));
        self.prune_shadowed_ids();
        self.nodes_removed |= removed > 0;
        removed
    }

    pub(crate) fn take_nodes_removed(&mut self) -> bool {
        std::mem::take(&mut self.nodes_removed)
    }

    /// Look up a node key by its element's `stable_id()`.
    ///
    /// Returns `None` when:
    /// - `id` is 0 (sentinel; never indexed).
    /// - No node with that stable id is currently in the arena.
    /// - The stable id has collided and the index currently points at a
    ///   different slot (callers that care should
    ///   [`Self::refresh_stable_id_index`] after any operation that may
    ///   rename stable ids in place).
    pub fn find_by_stable_id(&self, id: u64) -> Option<NodeKey> {
        if id == 0 {
            return None;
        }
        let key = *self.stable_id_index.get(&id)?;
        // Defensive: verify the slot still exists and matches. Stale
        // index entries should be impossible (insert/remove maintain the
        // invariant), but a missed refresh after a rare in-place id
        // change is cheaper to detect here than to debug later.
        let node = self.slots.get(key)?;
        let actual_id = node.element.borrow().stable_id();
        if actual_id == id {
            return Some(key);
        }
        (actual_id == 0 && self.taken_depths.borrow().contains_key(&key)).then_some(key)
    }

    fn prune_shadowed_ids(&mut self) {
        // A host can be temporarily replaced with a placeholder while removing
        // resource slots. Inspect slot generations only, never re-index hosts.
        self.shadowed_stable_ids.retain(|_, keys| {
            keys.retain(|key| self.slots.contains_key(*key));
            !keys.is_empty()
        });
    }

    pub(crate) fn unique_stable_target(&self, id: u64) -> Option<NodeKey> {
        if self.shadowed_stable_ids.contains_key(&id) {
            return None;
        }
        self.find_by_stable_id(id)
    }

    /// Borrow the full stable-id → NodeKey index. Used by the Phase A
    /// incremental commit path (`fiber_work`) which wants a
    /// `&FxHashMap<u64, NodeKey>` to pass into
    /// the incremental commit.
    pub(crate) fn stable_id_index(&self) -> &FxHashMap<u64, NodeKey> {
        &self.stable_id_index
    }

    /// Full rescan of live slots that rebuilds `stable_id_index` from
    /// scratch. Use after any bulk mutation that bypasses the normal
    /// `insert` / `remove` path (e.g. a cold boot replay, or a fallback
    /// from the incremental-commit path back to a full rebuild).
    ///
    /// Non-zero stable ids win by last-write order; duplicates produce a
    /// single index entry pointing at whichever slot is visited last.
    pub fn refresh_stable_id_index(&mut self) {
        self.shadowed_stable_ids.clear();
        let mut rebuilt =
            FxHashMap::with_capacity_and_hasher(self.stable_id_index.len(), Default::default());
        for (key, node) in self.slots.iter() {
            let sid = node.element.borrow().stable_id();
            if sid != 0
                && let Some(old) = rebuilt.insert(sid, key)
            {
                self.shadowed_stable_ids.entry(sid).or_default().push(old);
            }
        }
        if rebuilt != self.stable_id_index {
            self.stable_id_index = rebuilt;
            self.stable_id_index_revision = self.stable_id_index_revision.saturating_add(1);
        }
    }

    /// Separate from local/subtree mutations: an unvisited slot can change a
    /// native stable-ID lookup. Exhaustion prevents equality-based reuse.
    pub(crate) fn stable_id_index_revision(&self) -> Option<u64> {
        (self.stable_id_index_revision != u64::MAX).then_some(self.stable_id_index_revision)
    }

    /// Collect every element that must render through
    /// the deferred root-viewport phase (`Position::absolute()` +
    /// `ClipMode::Viewport`) in document order (DFS, root descendants only).
    ///
    /// Roots themselves are rendered through the main walk, so they are
    /// **excluded** — appending them would render the same element twice
    /// (once inline, once via the deferred phase) and scramble z-ordering
    /// for top-level viewport-clip shells like `<Window>`.
    pub(crate) fn collect_viewport_clip_nodes(
        &self,
    ) -> Vec<crate::view::base_component::DeferredRenderNode> {
        let mut out = Vec::new();
        for &root_key in &self.roots {
            let child_count = self
                .slots
                .get(root_key)
                .map(|node| node.children.len())
                .unwrap_or(0);
            for index in 0..child_count {
                if let Some(child_key) = self.child_key_at(root_key, index) {
                    self.collect_viewport_clip_nodes_subtree(child_key, &mut out);
                }
            }
        }
        out
    }

    fn collect_viewport_clip_nodes_subtree(
        &self,
        key: NodeKey,
        out: &mut Vec<crate::view::base_component::DeferredRenderNode>,
    ) {
        let Some(node) = self.slots.get(key) else {
            return;
        };
        if self.dirty_observation_holds(key, node) && !node.cached_subtree_defers.get() {
            return;
        }
        let element = node.element.borrow();
        if element.is_deferred_to_root_viewport_render() {
            let sid = element.stable_id();
            if sid != 0 {
                out.push(crate::view::base_component::DeferredRenderNode {
                    key,
                    stable_id: sid,
                });
            }
        }
        drop(element);
        for child in self.children_that_may_defer(key) {
            self.collect_viewport_clip_nodes_subtree(child, out);
        }
    }

    /// Keeps the popup stack in step with the tree: drops ids that no longer
    /// resolve in the arena, then appends every viewport-clip node not yet
    /// present to the top. The stack drives hit-test priority only; paint
    /// records deferred nodes in document order regardless of stack position.
    pub(crate) fn sync_popup_stack(&self, popup_stack: &mut crate::view::popup_stack::PopupStack) {
        popup_stack.compact(self);
        for node in self.collect_viewport_clip_nodes() {
            popup_stack.register(node.stable_id);
        }
    }

    fn collect_owned_subtree_keys(
        key: NodeKey,
        owned_children: &FxHashMap<NodeKey, Vec<NodeKey>>,
        out: &mut Vec<NodeKey>,
    ) {
        if let Some(children) = owned_children.get(&key) {
            for &child in children {
                Self::collect_owned_subtree_keys(child, owned_children, out);
            }
        }
        out.push(key);
    }

    fn collect_active_subtree_keys(&self, key: NodeKey, out: &mut Vec<NodeKey>) {
        let child_count = self
            .slots
            .get(key)
            .map(|node| node.children.len())
            .unwrap_or(0);
        for index in 0..child_count {
            if let Some(child) = self.child_key_at(key, index) {
                self.collect_active_subtree_keys(child, out);
            }
        }
        if self.slots.contains_key(key) {
            out.push(key);
        }
    }

    pub fn get(&self, key: NodeKey) -> Option<NodeGuard<'_>> {
        self.slots.get(key).map(Node::borrow)
    }

    pub fn get_mut(&self, key: NodeKey) -> Option<NodeMutGuard<'_>> {
        let guard = self.slots.get(key)?.borrow_mut();
        self.note_mutation(key);
        Some(guard)
    }

    /// Fallible mutable borrow — returns `None` when the slot is already
    /// borrowed. Use inside dispatch when a handler may recursively query
    /// its own element so the call returns gracefully instead of panicking.
    pub fn try_get_mut(&self, key: NodeKey) -> Option<NodeMutGuard<'_>> {
        let guard = self.slots.get(key)?.try_borrow_mut()?;
        self.note_mutation(key);
        Some(guard)
    }

    pub fn contains_key(&self, key: NodeKey) -> bool {
        self.slots.contains_key(key)
    }

    #[cfg(test)]
    pub(crate) fn arena_sync_node_count_for_test(&self) -> usize {
        self.arena_sync_nodes.len()
    }

    /// Clone the child list of `key`. Returning owned `Vec` lets the caller
    /// iterate and recurse without holding a `Ref` into the arena.
    pub fn children_of(&self, key: NodeKey) -> Vec<NodeKey> {
        self.slots
            .get(key)
            .map(|node| node.children.clone())
            .unwrap_or_default()
    }

    pub(crate) fn has_children(&self, key: NodeKey) -> bool {
        self.slots
            .get(key)
            .is_some_and(|node| !node.children.is_empty())
    }

    /// Allocation-free child access for hot whole-tree walks: one slot
    /// borrow per lookup instead of cloning the child Vec per node.
    pub fn child_key_at(&self, key: NodeKey, index: usize) -> Option<NodeKey> {
        self.slots
            .get(key)
            .and_then(|node| node.children.get(index).copied())
    }

    /// Whether the parent of `key`, if it has one, has it among its children.
    pub(crate) fn is_listed(&self, key: NodeKey) -> bool {
        self.slots
            .get(key)
            .is_some_and(|node| node.active_in_parent)
    }

    pub fn parent_of(&self, key: NodeKey) -> Option<NodeKey> {
        self.slots.get(key).and_then(|node| node.parent)
    }

    /// Walk the parent chain from `key` until reaching a node with no
    /// parent. Returns the topmost ancestor (the containing root) — or
    /// `key` itself if it is already a root or not present in the arena.
    pub fn root_for(&self, key: NodeKey) -> NodeKey {
        let mut current = key;
        while let Some(parent) = self.parent_of(current) {
            current = parent;
        }
        current
    }

    pub fn set_parent(&mut self, key: NodeKey, parent: Option<NodeKey>) {
        self.note_topology_change(key);
        let active = parent.is_none_or(|owner| {
            self.slots
                .get(owner)
                .is_some_and(|n| n.children.contains(&key))
        });
        if let Some(node) = self.slots.get_mut(key) {
            node.parent = parent;
            node.active_in_parent = active;
        }
        // Both old and new ancestor chains must lose their subtree proof.
        self.note_topology_change(key);
    }

    pub fn set_children(&mut self, key: NodeKey, children: Vec<NodeKey>) {
        self.note_topology_change(key);
        let Some(node) = self.slots.get_mut(key) else {
            return;
        };
        let previous = std::mem::take(&mut node.children);
        for old in previous {
            if let Some(child) = self.slots.get_mut(old)
                && child.parent == Some(key)
            {
                child.active_in_parent = false;
            }
        }
        for &next in &children {
            if let Some(child) = self.slots.get_mut(next)
                && child.parent == Some(key)
            {
                child.active_in_parent = true;
            }
        }
        let node = &mut self.slots[key];
        node.element.get_mut().sync_children_mirror(&children);
        node.child_watch = ChildWatch::of(&children);
        node.children = children;
    }

    pub fn push_child(&mut self, parent: NodeKey, child: NodeKey) {
        self.note_topology_change(parent);
        if let Some(node) = self.slots.get_mut(parent) {
            node.children.push(child);
            node.child_watch = ChildWatch::of(&node.children);
            node.element.get_mut().sync_children_mirror(&node.children);
            if let Some(child) = self.slots.get_mut(child)
                && child.parent == Some(parent)
            {
                child.active_in_parent = true;
            }
        }
    }

    /// Run the pre-layout sync hook only for hosts that opted in through
    /// `Layoutable::requires_arena_sync`.
    pub fn sync_registered_elements(&mut self) {
        // A sync hook may structurally mutate the arena, so iterate a stable
        // snapshot rather than borrowing the registration list across calls.
        let registered = self.arena_sync_nodes.clone();
        for key in registered {
            self.with_element_taken(key, |element, arena| {
                if element.requires_arena_sync() {
                    element.sync_arena(arena);
                }
            });
        }
    }

    /// Freeze paint-only resources for registered hosts after final layout.
    /// The element hook receives no arena reference, so this pass cannot
    /// invalidate layout by changing child topology.
    pub fn prepare_registered_paint_resources(
        &mut self,
        context: crate::view::base_component::PaintResourcePreparationContext,
    ) {
        let registered = self.arena_sync_nodes.clone();
        for key in registered {
            self.with_element_taken(key, |element, _arena| {
                if element.requires_paint_resource_preparation() {
                    element.prepare_paint_resources(context);
                }
            });
        }
    }

    /// Post-order refresh rooted at `key`. A subtree is reused only when its
    /// host observations and coherent parent links have been certified and its
    /// mutation revision has not changed; unknown hosts remain live observations.
    /// Updates [`Node::cached_subtree_dirty`] on every observed node. Each cache
    /// entry is `element.local_dirty_flags() ∪ arena_local_dirty ∪
    /// union(child.cached_subtree_dirty)`.
    ///
    /// Call once at the top of each layout pass so the subsequent
    /// measure/place hot loops can read the cache in O(1) instead of
    /// walking the whole subtree per node (the O(N²) trap that bit the
    /// arena refactor).
    pub fn refresh_subtree_dirty_cache(&self, key: NodeKey) -> DirtyFlags {
        self.slots.get(key).map_or(DirtyFlags::NONE, |node| {
            self.observe_subtree_dirty(key, node)
        })
    }

    fn observe_subtree_dirty(&self, key: NodeKey, node: &Node) -> DirtyFlags {
        let revision = self.subtree_mutation_revision_of(node);
        if revision.is_some() && node.dirty_observation_revision.get() == revision {
            crate::ui::work_profile::count(|p| p.dirty_subtree_reuses += 1);
            return node.cached_subtree_dirty.get();
        }
        crate::ui::work_profile::count(|p| p.dirty_observations += 1);
        let (
            mut aggregate,
            mut placement_eligibility,
            mut tracked,
            mut native_clear,
            mut animates,
            mut defers,
        ) = {
            use crate::view::base_component::{Element, Text};
            let host = node.element.borrow();
            let host = host.as_ref();
            // Most nodes: named, its answers need no dynamic calls.
            if let Some(element) = host.as_any().downcast_ref::<Element>() {
                (
                    element.local_dirty_flags(),
                    element.placement_eligibility_metadata(),
                    element.dirty_observation_is_tracked(),
                    true,
                    !crate::view::base_component::animation_hooks_are_noop(element),
                    element.is_deferred_to_root_viewport_render(),
                )
            } else {
                (
                    host.local_dirty_flags(),
                    host.placement_eligibility_metadata(),
                    host.dirty_observation_is_tracked(),
                    host.as_any().is::<Text>(),
                    !crate::view::base_component::animation_hooks_are_noop(host),
                    host.is_deferred_to_root_viewport_render(),
                )
            }
        };
        aggregate = aggregate.union(node.arena_local_dirty.get());
        // Preserve local render causes before layout consumes work flags.
        // A cached descendant's causes were already observed on its last miss.
        self.observe_render_causes(key, node, aggregate);
        let watch = node.dirt_watch();
        // The others are settled, which leaves all of this as it is.
        let unsettled = watch.and_then(|watch| watch.begin());
        for &child in unsettled.as_ref().unwrap_or(&node.children) {
            let Some(child_node) = self.slots.get(child) else {
                if let Some(watch) = watch {
                    watch.note(child);
                }
                placement_eligibility =
                    placement_eligibility.union(PlacementEligibilityMetadata::unknown());
                (native_clear, animates, defers, tracked) = (false, true, true, false);
                continue;
            };
            aggregate = aggregate.union(self.observe_subtree_dirty(child, child_node));
            placement_eligibility =
                placement_eligibility.union(child_node.cached_placement_eligibility.get());
            animates |= child_node.cached_subtree_animates.get();
            defers |= child_node.cached_subtree_defers.get();
            // Parent links carry invalidation. Never certify a subtree whose
            // wiring cannot carry a later child's mutation back to this node.
            let is_linked = child_node.parent == Some(key);
            native_clear &= is_linked && child_node.native_dirty_clear_subtree.get();
            tracked &= is_linked && child_node.dirty_observation_revision.get().is_some();
            if let Some(watch) = watch
                && watch.is_kept()
                && !self.is_settled(key, child_node)
            {
                watch.note(child);
            }
        }
        if let Some(watch) = watch {
            watch.finish();
        }
        node.cached_subtree_dirty.set(aggregate);
        node.native_dirty_clear_subtree.set(native_clear && tracked);
        node.cached_placement_eligibility.set(placement_eligibility);
        node.cached_subtree_animates.set(animates);
        node.cached_subtree_defers.set(defers);
        node.dirty_observation_revision
            .set(if tracked { revision } else { None });
        aggregate
    }

    /// True when the last dirty observation of `key`'s subtree still holds
    /// and found every animation hook in it a no-op.
    pub(crate) fn subtree_animation_idle(&self, key: NodeKey) -> bool {
        self.slots.get(key).is_some_and(|node| {
            self.dirty_observation_holds(key, node) && !node.cached_subtree_animates.get()
        })
    }

    /// Whether nothing in `key`'s subtree changed since it was last observed
    /// as a whole.
    fn dirty_observation_holds(&self, key: NodeKey, node: &Node) -> bool {
        let revision = self.subtree_mutation_revision(key);
        revision.is_some() && node.dirty_observation_revision.get() == revision
    }

    /// Bookkeeping clears change dirty observations without changing paint
    /// content. Invalidate this proof independently of the render journal.
    fn invalidate_dirty_observation(&self, key: NodeKey) {
        let mut next = Some(key);
        let mut child = key;
        for _ in 0..self.slots.len() {
            let Some(node_key) = next else {
                break;
            };
            let Some(node) = self.slots.get(node_key) else {
                break;
            };
            node.note_child_dirt(node_key, child);
            // An observation holds only over others that hold, so there is
            // none above one that was already dropped.
            if node.dirty_observation_revision.replace(None).is_none() {
                break;
            }
            child = node_key;
            next = node.parent;
        }
    }

    fn subtract_arena_dirty(&self, key: NodeKey, flags: DirtyFlags) {
        if let Some(node) = self.slots.get(key) {
            let old = node.arena_local_dirty.get();
            let new = old.without(flags);
            if new != old {
                node.arena_local_dirty.set(new);
                self.invalidate_dirty_observation(key);
            }
        }
    }

    /// Fast read of Phase 5b cached placement eligibility metadata.
    ///
    /// The cache is refreshed by [`Self::refresh_subtree_dirty_cache`]. A
    /// caller that has not run that pre-pass must treat this as stale or
    /// pessimistic scaffold data, not as permission to skip placement.
    pub(crate) fn cached_placement_eligibility_metadata(
        &self,
        key: NodeKey,
    ) -> PlacementEligibilityMetadata {
        self.slots
            .get(key)
            .map(|node| node.cached_placement_eligibility.get())
            .unwrap_or_else(PlacementEligibilityMetadata::unknown)
    }

    /// Record arena-owned local dirty bits for `key` and bubble the same
    /// bits into the cached subtree aggregate for its ancestors.
    ///
    /// This is a shadow invalidation path for future migration work. It
    /// does not mutate `element.local_dirty_flags()` and does not affect
    /// the formal full-root layout refresh, which still uses
    /// [`Self::refresh_subtree_dirty_cache`].
    pub fn mark_dirty(&self, key: NodeKey, flags: DirtyFlags) {
        self.mark_dirty_noting(key, flags, NodeChange::Mutation);
    }

    /// [`Self::mark_dirty`] after an own move of `key` ([`NodeChange::Move`]).
    /// The flags schedule the passes that place it again, and that place
    /// reports what really changed, or only draw it again. Its dirty bits count as observed render
    /// causes: what a recording reads did not change, so no reader of the
    /// mutation history has anything to redo, and the new position reaches
    /// planning as a property change.
    pub(crate) fn mark_moved_dirty(&self, key: NodeKey, flags: DirtyFlags) {
        self.mark_dirty_noting(key, flags, NodeChange::Move);
        if let Some(node) = self.slots.get(key) {
            let moved = node
                .element
                .borrow()
                .local_dirty_flags()
                .union(node.arena_local_dirty.get());
            node.pending_render_changes
                .set(node.pending_render_changes.get().union(moved));
        }
        // The subtree revision stays, so it no longer covers the cached
        // dirty observations up the ancestor chain.
        self.invalidate_dirty_observation(key);
    }

    fn mark_dirty_noting(&self, key: NodeKey, flags: DirtyFlags, change: NodeChange) {
        if flags.is_empty() {
            return;
        }

        let Some(node) = self.slots.get(key) else {
            return;
        };
        self.note_change(key, Some(change));
        if change != NodeChange::Move {
            node.record_render_causes(flags);
        }
        node.arena_local_dirty
            .set(node.arena_local_dirty.get().union(flags));
        self.bubble_cached_subtree_dirty(key, flags);
    }

    /// Shadow dirty propagation for incremental layout experiments.
    ///
    /// ORs `flags` into `Node::cached_subtree_dirty` for `key` and each
    /// ancestor. This does not mutate the element's own dirty flags and
    /// does not change the formal layout pass, which still uses
    /// [`Self::refresh_subtree_dirty_cache`] as its full refresh path.
    #[allow(dead_code)]
    pub(crate) fn bubble_cached_subtree_dirty(
        &self,
        key: NodeKey,
        flags: crate::view::base_component::DirtyFlags,
    ) {
        if flags.is_empty() {
            return;
        }

        let mut current = Some(key);
        let mut child = key;
        while let Some(node_key) = current {
            let Some(node) = self.slots.get(node_key) else {
                return;
            };
            node.note_child_dirt(node_key, child);
            node.cached_subtree_dirty
                .set(node.cached_subtree_dirty.get().union(flags));
            child = node_key;
            current = node.parent;
        }
    }

    /// Recompute cached subtree dirty flags for `key`, then repeat for
    /// each ancestor.
    ///
    /// Use after a node clears local dirty flags in an incremental path.
    /// Unlike [`Self::bubble_cached_subtree_dirty`], this can remove stale
    /// aggregate bits because each visited node is rebuilt from its current
    /// local dirty state and direct children caches.
    ///
    /// This is still shadow-state repair: while the formal layout pass has
    /// not moved ownership away from `Element::local_dirty_flags()`, the
    /// incremental cache must reflect `element.local_dirty_flags() ∪
    /// arena_local_dirty ∪ children.cached_subtree_dirty` so arena-owned mark
    /// and clear operations do not fight each other.
    #[allow(dead_code)]
    pub(crate) fn repair_cached_subtree_dirty_ancestors(
        &self,
        key: NodeKey,
    ) -> crate::view::base_component::DirtyFlags {
        use crate::view::base_component::DirtyFlags;

        let mut current = Some(key);
        let mut last = DirtyFlags::NONE;
        let mut child = key;
        while let Some(node_key) = current {
            let Some(node) = self.slots.get(node_key) else {
                return last;
            };
            node.note_child_dirt(node_key, child);

            let previous = node.cached_subtree_dirty.get();
            let mut aggregate = node
                .element
                .borrow()
                .local_dirty_flags()
                .union(node.arena_local_dirty.get());

            let unsettled = node.unsettled_children();
            let children = unsettled.as_ref().unwrap_or(&node.children);
            #[cfg(test)]
            self.dirty_repair_child_visits
                .set(self.dirty_repair_child_visits.get() + children.len());
            for &child in children {
                aggregate = aggregate.union(self.cached_subtree_dirty(child));
            }

            node.cached_subtree_dirty.set(aggregate);
            last = aggregate;
            // Ancestor aggregates take this node's cache as their input;
            // when it did not change they are already consistent — stop
            // the climb. This keeps the common no-dirty-change access
            // O(children) instead of O(depth × children).
            if aggregate == previous {
                break;
            }
            child = node_key;
            current = node.parent;
        }
        last
    }

    /// Clear arena-owned local dirty bits for `key`, then repair the cached
    /// subtree aggregate from that node up to the root.
    ///
    /// This only mutates [`Node::arena_local_dirty`]. Element-owned dirty
    /// flags remain the formal source for the current layout pass, and repair
    /// keeps both sources unioned in the shadow cache while migration is in
    /// progress.
    pub fn clear_arena_dirty(&self, key: NodeKey, flags: DirtyFlags) {
        if flags.is_empty() {
            return;
        }

        self.subtract_arena_dirty(key, flags);
        self.repair_cached_subtree_dirty_ancestors(key);
    }

    /// Clear arena-owned local dirty bits for every node in `key`'s subtree,
    /// then repair cached subtree dirty aggregates once from `key` upward.
    ///
    /// This does not mutate `Element::local_dirty_flags()`. Element-owned
    /// dirty bits remain part of each cached aggregate while the invalidation
    /// migration is in progress.
    pub fn clear_arena_dirty_subtree(&self, key: NodeKey, flags: DirtyFlags) {
        if flags.is_empty() {
            return;
        }

        let mut subtree = Vec::new();
        self.collect_active_subtree_keys(key, &mut subtree);
        if subtree.is_empty() {
            return;
        }

        for node_key in &subtree {
            self.subtract_arena_dirty(*node_key, flags);
        }

        for node_key in &subtree {
            let Some(node) = self.slots.get(*node_key) else {
                continue;
            };
            let (child_count, mut aggregate) = {
                let element = node.element.borrow();
                (
                    node.children.len(),
                    element
                        .local_dirty_flags()
                        .union(node.arena_local_dirty.get()),
                )
            };

            for index in 0..child_count {
                if let Some(child) = self.child_key_at(*node_key, index) {
                    aggregate = aggregate.union(self.cached_subtree_dirty(child));
                }
            }

            node.cached_subtree_dirty.set(aggregate);
        }

        // The post-order loop above already wrote fresh aggregates for the
        // whole subtree (including `key`), so the ancestor climb must start
        // at the parent: repair's no-change early-out would otherwise see
        // `key` unchanged and stop before reaching stale ancestors.
        if let Some(parent) = self.parent_of(key) {
            self.repair_cached_subtree_dirty_ancestors(parent);
        }
    }

    /// Clear arena-owned dirty bits only along branches whose refreshed
    /// subtree cache intersects `flags`.
    ///
    /// Unlike [`Self::clear_arena_dirty_subtree`], this is a layout-pass hot
    /// path and requires a current (or conservatively dirty) subtree cache.
    /// Clean sibling branches are left untouched and keep their already-valid
    /// aggregate, so clearing one dirty leaf costs O(dirty branches + depth)
    /// rather than O(the entire root subtree).
    pub(crate) fn clear_cached_arena_dirty_subtree(&self, key: NodeKey, flags: DirtyFlags) {
        if flags.is_empty() || !self.subtree_dirty_intersects(key, flags) {
            return;
        }

        if let Some(node) = self.slots.get(key) {
            self.clear_arena_dirty_branch(key, node, flags);
        }
        if let Some(parent) = self.parent_of(key) {
            self.repair_cached_subtree_dirty_ancestors(parent);
        }
    }

    /// [`Self::clear_cached_arena_dirty_subtree`] below its entry checks.
    fn clear_arena_dirty_branch(&self, key: NodeKey, node: &Node, flags: DirtyFlags) {
        if !node.cached_subtree_dirty.get().intersects(flags) {
            return;
        }
        let mut aggregate = DirtyFlags::NONE;
        let unsettled = node.unsettled_children();
        for &child in unsettled.as_ref().unwrap_or(&node.children) {
            if let Some(child_node) = self.slots.get(child) {
                self.clear_arena_dirty_branch(child, child_node, flags);
                aggregate = aggregate.union(child_node.cached_subtree_dirty.get());
            }
        }
        let old = node.arena_local_dirty.get();
        let new = old.without(flags);
        if new != old {
            node.arena_local_dirty.set(new);
            self.invalidate_dirty_observation(key);
        }
        let local = node.element.borrow().local_dirty_flags();
        node.cached_subtree_dirty
            .set(aggregate.union(new).union(local));
    }

    /// Clears `flags` in the whole subtree, the hosts' own as well as the
    /// arena's, if its dirty observation holds and only native hosts are in
    /// it. Returns whether that was so. Such hosts do nothing but drop the
    /// bits, so one walk along the dirty branches is enough. What it leaves
    /// clean keeps its observation: nothing else in that depends on the bits.
    ///
    /// The cached flags of the ancestors stay as they are, for the caller to
    /// repair once: it may clear many children of one parent.
    pub(crate) fn clear_native_dirty_subtree(&self, key: NodeKey, flags: DirtyFlags) -> bool {
        let Some(node) = self.slots.get(key) else {
            return false;
        };
        if !node.native_dirty_clear_subtree.get() || !self.dirty_observation_holds(key, node) {
            return false;
        }
        if node.cached_subtree_dirty.get().intersects(flags) {
            self.clear_native_dirty_branch(node, flags);
            if let Some(parent) = node.parent {
                self.invalidate_dirty_observation(parent);
            }
        }
        true
    }

    fn clear_native_dirty_branch(&self, node: &Node, flags: DirtyFlags) {
        use crate::view::base_component::Element;
        crate::ui::work_profile::count(|p| p.dirty_clear_visits += 1);
        let host_flags = {
            let mut host = node.element.borrow_mut();
            match host.as_any_mut().downcast_mut::<Element>() {
                Some(element) => {
                    element.clear_local_dirty_flags(flags);
                    element.local_dirty_flags()
                }
                None => {
                    host.clear_local_dirty_flags(flags);
                    host.local_dirty_flags()
                }
            }
        };
        let arena_flags = node.arena_local_dirty.get().without(flags);
        node.arena_local_dirty.set(arena_flags);
        let mut aggregate = host_flags.union(arena_flags);
        // A bit that stays is observed again: it can be the cause of another
        // render once this one is acknowledged.
        let mut holds = aggregate.is_empty();
        let unsettled = node.unsettled_children();
        for child in unsettled.as_ref().unwrap_or(&node.children) {
            let Some(child) = self.slots.get(*child) else {
                continue;
            };
            if child.cached_subtree_dirty.get().intersects(flags) {
                self.clear_native_dirty_branch(child, flags);
            }
            aggregate = aggregate.union(child.cached_subtree_dirty.get());
            holds &= child.dirty_observation_revision.get().is_some();
        }
        node.cached_subtree_dirty.set(aggregate);
        if !holds {
            node.dirty_observation_revision.set(None);
        }
    }

    /// Fast O(1) read of the cached aggregate dirty flags for the subtree
    /// rooted at `key`. The cache is stale unless
    /// [`Self::refresh_subtree_dirty_cache`] has been called this pass.
    pub fn cached_subtree_dirty(&self, key: NodeKey) -> crate::view::base_component::DirtyFlags {
        self.slots
            .get(key)
            .map(|node| node.cached_subtree_dirty.get())
            .unwrap_or(crate::view::base_component::DirtyFlags::NONE)
    }

    /// Read-side API for future incremental traversal gating.
    ///
    /// This is an O(1) query against the current cached subtree aggregate; it
    /// does not walk or refresh the subtree. Correctness depends on callers
    /// having already refreshed or repaired the cache through the appropriate
    /// dirty-cache path. This does not change formal layout/render traversal
    /// behavior.
    pub fn subtree_dirty_intersects(&self, key: NodeKey, flags: DirtyFlags) -> bool {
        self.slots
            .get(key)
            .map(|node| node.cached_subtree_dirty.get().intersects(flags))
            .unwrap_or(false)
    }

    /// Read-side API for future incremental traversal gating.
    ///
    /// This is an O(1) query against the current cached subtree aggregate; it
    /// does not walk or refresh the subtree. Correctness depends on callers
    /// having already refreshed or repaired the cache through the appropriate
    /// dirty-cache path. This does not change formal layout/render traversal
    /// behavior.
    pub fn subtree_dirty_contains(&self, key: NodeKey, flags: DirtyFlags) -> bool {
        self.slots
            .get(key)
            .map(|node| node.cached_subtree_dirty.get().contains(flags))
            .unwrap_or(false)
    }

    /// Fast read of the arena-owned local dirty bits for `key`.
    pub fn arena_local_dirty(&self, key: NodeKey) -> DirtyFlags {
        self.slots
            .get(key)
            .map(|node| node.arena_local_dirty.get())
            .unwrap_or(DirtyFlags::NONE)
    }

    /// Iterator over every live (key, Node) pair. Each yielded item holds a
    /// `Ref` — release it before mutating the same slot.
    pub fn iter(&self) -> impl Iterator<Item = (NodeKey, NodeGuard<'_>)> {
        self.slots.iter().map(|(key, node)| (key, node.borrow()))
    }

    fn begin_element_take(&self, key: NodeKey) {
        let mut depths = self.taken_depths.borrow_mut();
        *depths.entry(key).or_insert(0) += 1;
    }

    fn finish_element_take(&self, key: NodeKey) {
        let mut depths = self.taken_depths.borrow_mut();
        let Some(depth) = depths.get_mut(&key) else {
            return;
        };
        if *depth <= 1 {
            depths.remove(&key);
        } else {
            *depth -= 1;
        }
    }

    /// Take the element out of slot `key`, run `f` with exclusive access
    /// to the element plus an unaliased `&mut NodeArena` (the slot
    /// temporarily holds a [`Placeholder`]), then put the real element
    /// back. If `f` panics, the element is restored before the panic resumes,
    /// so a host-level unwind boundary cannot observe a placeholder slot.
    ///
    /// Returns `None` if `key` is missing. During `f`, looking up `key`
    /// again in the arena yields the placeholder — callers are expected
    /// not to re-enter their own slot.
    pub fn with_element_taken<R>(
        &mut self,
        key: NodeKey,
        f: impl FnOnce(&mut Box<dyn ElementTrait>, &mut NodeArena) -> R,
    ) -> Option<R> {
        self.note_mutation(key);
        self.take_element(key, f)
    }

    /// [`Self::with_element_taken`] for a callback that only moves the
    /// node's placed geometry rigidly with an ancestor. Records a translation
    /// instead of a mutation, so relative observations of the node survive.
    pub(crate) fn with_element_translated<R>(
        &mut self,
        key: NodeKey,
        f: impl FnOnce(&mut Box<dyn ElementTrait>, &mut NodeArena) -> R,
    ) -> Option<R> {
        let result = self.take_element(key, f)?;
        self.note_translation(key);
        Some(result)
    }

    /// [`Self::with_element_taken`] for a callback that reports afterwards
    /// whether it mutated the node, moved or translated it, or left it as it
    /// was (`None`).
    pub(crate) fn with_element_taken_classified<R>(
        &mut self,
        key: NodeKey,
        f: impl FnOnce(&mut Box<dyn ElementTrait>, &mut NodeArena) -> (R, Option<NodeChange>),
    ) -> Option<R> {
        let (result, change) = self.take_element(key, f)?;
        self.note_change(key, change);
        Some(result)
    }

    fn note_change(&self, key: NodeKey, change: Option<NodeChange>) {
        match change {
            Some(NodeChange::Mutation) => self.note_mutation(key),
            Some(NodeChange::Translation) => self.note_translation(key),
            Some(NodeChange::Move) => self.note_move(key),
            Some(NodeChange::Repaint) => self.note_repaint(key),
            None => {}
        }
    }

    fn take_element<R>(
        &mut self,
        key: NodeKey,
        f: impl FnOnce(&mut Box<dyn ElementTrait>, &mut NodeArena) -> R,
    ) -> Option<R> {
        // Phase 1: swap the real element out for a placeholder. Mutable arena
        // access reaches the element RefCell through `get_mut()` without a
        // runtime borrow check.
        let taken: Box<dyn ElementTrait> = {
            let node = self.slots.get_mut(key)?;
            std::mem::replace(node.element.get_mut(), Box::new(Placeholder))
        };
        self.begin_element_take(key);

        // RAII guard owns the real element throughout the callback and restores
        // it on both normal return and unwinding.
        struct Guard<'a> {
            arena: &'a mut NodeArena,
            key: NodeKey,
            taken: Option<Box<dyn ElementTrait>>,
        }
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                if let Some(element) = self.taken.take() {
                    // Normal path: put the real element back.
                    if let Some(node) = self.arena.slots.get_mut(self.key) {
                        *node.element.get_mut() = element;
                    }
                }
                self.arena.finish_element_take(self.key);
            }
        }

        let mut guard = Guard {
            arena: self,
            key,
            taken: Some(taken),
        };

        let result = f(
            guard
                .taken
                .as_mut()
                .expect("guard initialised with element"),
            guard.arena,
        );
        drop(guard);
        Some(result)
    }

    /// Take an element for mutation and provide a scoped invalidation
    /// context that records arena-owned dirty bits.
    ///
    /// This is intentionally opt-in scaffold for future setter migration;
    /// existing call sites keep using [`Self::with_element_taken`] until
    /// they are moved one by one.
    pub fn mutate_element_with_invalidation<R>(
        &mut self,
        key: NodeKey,
        f: impl FnOnce(&mut Box<dyn ElementTrait>, &mut InvalidationContext<'_>) -> R,
    ) -> Option<R> {
        let result = self.with_element_taken(key, |element, arena| {
            let mut cx = InvalidationContext { arena, key };
            f(element, &mut cx)
        });
        if result.is_some() {
            self.repair_cached_subtree_dirty_ancestors(key);
        }
        result
    }

    /// [`Self::mutate_element_with_invalidation`] for a callback that says
    /// afterwards how it changed the node. The arena takes over the dirty bits
    /// the element is left with, unless nothing changed.
    pub(crate) fn mutate_element_classified(
        &mut self,
        key: NodeKey,
        f: impl FnOnce(&mut dyn ElementTrait) -> Option<NodeChange>,
    ) {
        let outcome = self.with_element_taken_classified(key, |element, _| {
            let change = f(element.as_mut());
            let flags = element.local_dirty_flags();
            // Marking it dirty notes the change.
            ((change, flags), change.filter(|_| flags.is_empty()))
        });
        if let Some((Some(change), flags)) = outcome {
            self.mark_dirty_noting(key, flags, change);
            self.repair_cached_subtree_dirty_ancestors(key);
        }
    }

    /// Read-side variant of [`Self::mutate_element_with_invalidation`].
    ///
    /// This mirrors [`Self::with_element_taken_ref`] for dispatch paths
    /// that hold `&NodeArena` while still allowing controlled arena-owned
    /// dirty propagation through the scoped invalidation context.
    pub fn mutate_element_ref_with_invalidation<R>(
        &self,
        key: NodeKey,
        f: impl FnOnce(&mut Box<dyn ElementTrait>, &mut RefInvalidationContext<'_>) -> R,
    ) -> Option<R> {
        let result = self.with_element_taken_ref(key, |element, arena| {
            arena.note_taken_scroll_extent(key, element.as_ref());
            let mut cx = RefInvalidationContext { arena, key };
            f(element, &mut cx)
        });
        if result.is_some() {
            self.repair_cached_subtree_dirty_ancestors(key);
        }
        result
    }

    /// Mirror local invalidation after an input callback. Marking already
    /// propagates additions. Only removal of local bits can require a scan
    /// of child caches, after the real element has replaced its placeholder.
    pub(crate) fn dispatch_to_element(
        &self,
        key: NodeKey,
        dispatch: impl FnOnce(&mut dyn ElementTrait),
    ) -> bool {
        let Some((before, after)) = self.with_element_taken_ref(key, |element, arena| {
            arena.note_taken_scroll_extent(key, element.as_ref());
            let before = element.local_dirty_flags();
            dispatch(element.as_mut());
            (before, element.local_dirty_flags())
        }) else {
            return false;
        };
        self.mark_dirty(key, after);
        if !after.contains(before) {
            self.repair_cached_subtree_dirty_ancestors(key);
        }
        true
    }

    /// Read-side counterpart of [`Self::with_element_taken`] for dispatch
    /// paths that only need `&NodeArena` inside the callback. Takes
    /// `&self` so dispatch sites can share-borrow the arena while a
    /// handler walks the tree (see `EventTarget` lazy accessors).
    ///
    /// The element is still swapped in place via the slot's inner
    /// `RefCell` so the callback receives `&mut Box<dyn ElementTrait>`
    /// for mutation of element-internal state. Structural mutation
    /// (insert / remove) remains on the `&mut self` API.
    pub fn with_element_taken_ref<R>(
        &self,
        key: NodeKey,
        f: impl FnOnce(&mut Box<dyn ElementTrait>, &NodeArena) -> R,
    ) -> Option<R> {
        self.note_mutation(key);
        self.take_element_ref(key, f)
    }

    /// [`Self::with_element_taken_ref`] for a callback that reports
    /// afterwards how it changed the node, as
    /// [`Self::with_element_taken_classified`] does.
    pub(crate) fn with_element_taken_ref_classified<R>(
        &self,
        key: NodeKey,
        f: impl FnOnce(&mut Box<dyn ElementTrait>, &NodeArena) -> (R, Option<NodeChange>),
    ) -> Option<R> {
        let (result, change) = self.take_element_ref(key, f)?;
        self.note_change(key, change);
        Some(result)
    }

    fn take_element_ref<R>(
        &self,
        key: NodeKey,
        f: impl FnOnce(&mut Box<dyn ElementTrait>, &NodeArena) -> R,
    ) -> Option<R> {
        let node = self.slots.get(key)?;
        let taken: Box<dyn ElementTrait> = {
            let mut element = node.element.borrow_mut();
            std::mem::replace(&mut *element, Box::new(Placeholder))
        };
        self.begin_element_take(key);

        struct Guard<'a> {
            arena: &'a NodeArena,
            key: NodeKey,
            taken: Option<Box<dyn ElementTrait>>,
        }
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                if let Some(element) = self.taken.take() {
                    if let Some(node) = self.arena.slots.get(self.key) {
                        *node.element.borrow_mut() = element;
                    }
                }
                self.arena.finish_element_take(self.key);
            }
        }

        let mut guard = Guard {
            arena: self,
            key,
            taken: Some(taken),
        };

        let result = f(
            guard
                .taken
                .as_mut()
                .expect("guard initialised with element"),
            guard.arena,
        );
        drop(guard);
        Some(result)
    }
}

impl std::fmt::Debug for NodeArena {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeArena")
            .field("len", &self.slots.len())
            .field("roots", &self.roots)
            .finish()
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod stable_id_index_revision_tests;
