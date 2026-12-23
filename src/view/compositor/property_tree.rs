//! Retained transform / clip / effect / scroll property trees.
//!
//! These trees are not yet render truth.  They retain stable `NodeKey` based
//! identity and classify resolved property changes while the existing render
//! and dirty paths remain authoritative.

use glam::{Mat4, Vec2};
use rustc_hash::{FxHashMap, FxHashSet};
use slotmap::Key;

use crate::view::base_component::{
    Rect, ScrollAxisSnapshot, ScrollGeometryObservation, ScrollGeometrySnapshot,
    ScrollbarOverlayWitness, ScrollbarPaintStateWitness, Size, SpatialPositionReferenceSnapshot,
    canonical_horizontal_scrollbar_geometry, canonical_vertical_scrollbar_geometry,
    logical_scissor_for_clip_rect,
};
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::node_map::NodeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TransformNodeId(pub(crate) NodeKey);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct EffectNodeId(pub(crate) NodeKey);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ScrollNodeId(pub(crate) NodeKey);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LayoutPositionNodeId(pub(crate) NodeKey);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct VisualOffsetNodeId(pub(crate) NodeKey);

/// A node of the snap chain, by its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SnapNodeId(pub(crate) NodeKey);

/// Where an owner meets the pixel grid. Recording never snaps: each point, in
/// order, snaps the paint offset reaching the owner when it is drawn. An
/// owner without points paints at its parent's offset.
///
/// This chain follows the component tree, not the paint order. Every owner
/// has a node, so the chain also says which owner is inside which.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SnapNode {
    pub(crate) parent: Option<SnapNodeId>,
    /// The layout frame the points are relative to, which moves them with it;
    /// `None` is the viewport.
    pub(crate) frame: Option<LayoutPositionNodeId>,
    pub(crate) points: [Option<[f32; 2]>; 2],
}

/// Bit for bit, as positions are derived.
impl PartialEq for SnapNode {
    fn eq(&self, other: &Self) -> bool {
        let bits = |node: &Self| {
            node.points
                .map(|point| point.map(|at| at.map(f32::to_bits)))
        };
        (self.parent, self.frame, bits(self)) == (other.parent, other.frame, bits(other))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpatialPositionReference {
    Viewport,
    LayoutParent(Option<NodeKey>),
    /// Named anchor's visual border-box origin. Projection resolves this from
    /// the anchor's layout-position and visual-offset chains; its transform
    /// and the flattened compatibility viewport position are not inputs.
    ///
    /// C0b deliberately preserves placement compatibility: the anchor and
    /// anchored owner visual chains are evaluated independently, so a shared
    /// visual ancestor contributes once through each chain.
    /// `Element::register_anchor_snapshot` stores the anchor's
    /// `layout_state.layout_position` in `PLACEMENT_RUNTIME.anchors` after
    /// placement has added the inherited and local visual offsets, while the
    /// anchored owner's `LayoutPlacement` carries its visual offsets
    /// independently. Revalidate this compatibility contract if either call
    /// site changes. Anchor transforms and anchor references carrying
    /// `reference_scroll` remain unsupported; both require explicit capability
    /// work before the full Stage C corpus.
    Anchor(NodeKey),
}

/// Composition-invariant placement edge captured before scroll subtraction.
/// The translation is relative to `reference`, not an absolute viewport
/// position reconstructed from `layout_flow_position`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LayoutPositionNode {
    pub(crate) owner: NodeKey,
    pub(crate) reference: SpatialPositionReference,
    /// Scroll edge subtracted from this placement by the referenced parent's
    /// child layout context. It names the exact scroll node
    /// rather than leaving it to be inferred from the owner.
    pub(crate) reference_scroll: Option<ScrollNodeId>,
    pub(crate) translation_at_scroll_zero: Vec2,
    pub(crate) child_reference_offset_at_scroll_zero: Vec2,
    pub(crate) generation: u64,
}

/// Owner-local layout-transition offset. Ancestor visual offsets are carried
/// by their own nodes; this payload is never cumulative and never raster
/// identity.
#[derive(Clone, Copy, Debug)]
pub(crate) struct VisualOffsetNode {
    pub(crate) owner: NodeKey,
    pub(crate) parent: Option<VisualOffsetNodeId>,
    pub(crate) offset: Vec2,
    pub(crate) generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ClipNodeRole {
    SelfClip,
    ContentsClip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ClipNodeId {
    pub(crate) owner: NodeKey,
    pub(crate) role: ClipNodeRole,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PropertyTreeState {
    pub(crate) transform: Option<TransformNodeId>,
    pub(crate) clip: Option<ClipNodeId>,
    pub(crate) effect: Option<EffectNodeId>,
    pub(crate) scroll: Option<ScrollNodeId>,
    pub(crate) layout_position: Option<LayoutPositionNodeId>,
    pub(crate) visual_offset: Option<VisualOffsetNodeId>,
}

impl PropertyTreeState {
    /// The state without the dimensions that only place content.
    pub(crate) const fn legacy_boundary_dimensions(self) -> Self {
        Self {
            layout_position: None,
            visual_offset: None,
            ..self
        }
    }

    pub(crate) fn legacy_boundary_eq(self, other: Self) -> bool {
        self.legacy_boundary_dimensions() == other.legacy_boundary_dimensions()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NodePropertyState {
    /// Properties that apply while painting the node itself.
    pub(crate) paint: PropertyTreeState,
    /// Properties inherited by the node's authoritative arena children.
    pub(crate) descendants: PropertyTreeState,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TransformNode {
    pub(crate) owner: NodeKey,
    pub(crate) parent: Option<TransformNodeId>,
    /// Unconjugated authored transform in the owner's local reference box.
    /// It is not ancestor-composed and contains no layout position, scroll
    /// offset, or transition visual offset. Consumers combine it with
    /// `local_origin` to form the node-local conjugated transform.
    pub(crate) local_matrix: Mat4,
    pub(crate) local_origin: glam::Vec3,
    /// Revision of only `local_matrix` / `local_origin`; unlike `generation`,
    /// it remains stable when the transform is reparented.
    pub(crate) local_generation: u64,
    /// Revision of the node's place in the tree: a new node or a new parent.
    /// A new matrix or origin keeps it, as recorded paint never reads them.
    pub(crate) generation: u64,
}

/// Arena-independent, owning copy of one transform-tree node: only the
/// position-independent authored source. The owner's viewport transform is
/// derived when drawing, so moving an
/// ancestor never changes this snapshot.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TransformNodeSnapshot {
    pub(crate) id: TransformNodeId,
    pub(crate) owner: NodeKey,
    pub(crate) parent: Option<TransformNodeId>,
    pub(crate) local_matrix: Mat4,
    pub(crate) local_origin: glam::Vec3,
    pub(crate) local_generation: u64,
    pub(crate) generation: u64,
}

impl PartialEq for TransformNodeSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.owner == other.owner
            && self.parent == other.parent
            && self.local_matrix.to_cols_array().map(f32::to_bits)
                == other.local_matrix.to_cols_array().map(f32::to_bits)
            && self.local_origin.to_array().map(f32::to_bits)
                == other.local_origin.to_array().map(f32::to_bits)
            && self.local_generation == other.local_generation
            && self.generation == other.generation
    }
}

impl Eq for TransformNodeSnapshot {}

impl TransformNodeSnapshot {
    /// Whether the node can be drawn with, apart from its parent.
    pub(crate) fn has_valid_values(&self) -> bool {
        !(self.id.0 != self.owner
            || self.owner.is_null()
            || self.local_generation == 0
            || self.generation == 0
            || self
                .local_matrix
                .to_cols_array()
                .into_iter()
                .chain(self.local_origin.to_array())
                .any(|value| !value.is_finite()))
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LayoutPositionNodeSnapshot {
    pub(crate) id: LayoutPositionNodeId,
    pub(crate) owner: NodeKey,
    pub(crate) reference: SpatialPositionReference,
    pub(crate) reference_scroll: Option<ScrollNodeId>,
    pub(crate) translation_at_scroll_zero: Vec2,
    pub(crate) child_reference_offset_at_scroll_zero: Vec2,
    pub(crate) generation: u64,
}

impl PartialEq for LayoutPositionNodeSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.owner == other.owner
            && self.reference == other.reference
            && self.reference_scroll == other.reference_scroll
            && self.translation_at_scroll_zero.to_array().map(f32::to_bits)
                == other
                    .translation_at_scroll_zero
                    .to_array()
                    .map(f32::to_bits)
            && self
                .child_reference_offset_at_scroll_zero
                .to_array()
                .map(f32::to_bits)
                == other
                    .child_reference_offset_at_scroll_zero
                    .to_array()
                    .map(f32::to_bits)
            && self.generation == other.generation
    }
}

impl Eq for LayoutPositionNodeSnapshot {}

#[derive(Clone, Copy, Debug)]
pub(crate) struct VisualOffsetNodeSnapshot {
    pub(crate) id: VisualOffsetNodeId,
    pub(crate) owner: NodeKey,
    pub(crate) parent: Option<VisualOffsetNodeId>,
    pub(crate) offset: Vec2,
    pub(crate) generation: u64,
}

impl PartialEq for VisualOffsetNodeSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.owner == other.owner
            && self.parent == other.parent
            && self.offset.to_array().map(f32::to_bits) == other.offset.to_array().map(f32::to_bits)
            && self.generation == other.generation
    }
}

impl Eq for VisualOffsetNodeSnapshot {}

// Scratch sets/vectors are reused across roots of the same immutable graph.
// This retains the exact cycle checks and arithmetic order without allocating
// one transient hash set for every owner on every resolution.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PropertyTreeValidationError {
    NonFiniteTransform(NodeKey),
    /// The host is a legitimate scroll container, but it does not report
    /// an exact rectangular contents clip.
    ScrollContractUnavailable(NodeKey),
    /// A host returned a snapshot, but its fields do not form one complete,
    /// internally consistent scroll observation.
    InvalidScrollGeometrySnapshot(NodeKey),
}

/// Spatial decomposition failures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpatialTreeValidationError {
    MissingLocalTransform(NodeKey),
    NonFiniteLocalTransform(NodeKey),
    InvalidSpatialPlacement(NodeKey),
    MissingSpatialReference(NodeKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipBehavior {
    Intersect,
    Replace,
}

/// Clip geometry in the frame its producer observes it in.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ClipGeometry {
    /// Rect relative to its owner's layout origin. It is invariant under any
    /// translation of the owner; drawing places it at the owner's
    /// viewport position and snaps it to the logical pixel grid.
    OwnerLocal(Rect),
    /// Logical scissor in viewport space: a viewport-fixed clip, or an
    /// owner-local clip that has been placed.
    Viewport([u32; 4]),
}

impl PartialEq for ClipGeometry {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::OwnerLocal(a), Self::OwnerLocal(b)) => rect_bits_equal(*a, *b),
            (Self::Viewport(a), Self::Viewport(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for ClipGeometry {}

/// What an `AnchorParent` clip is resolved from is what its anchor paints
/// under, so the masks around both of them stay.
fn mask_scope(
    arena: &NodeArena,
    owner: NodeKey,
    element: &dyn crate::view::base_component::ElementTrait,
    clip: Option<ClipGeometry>,
) -> Option<NodeKey> {
    if !clip?.is_owner_local() {
        return None;
    }
    let placement = element.compositor_spatial_placement_snapshot();
    let anchor = match placement.map(|placement| placement.reference()) {
        Some(SpatialPositionReferenceSnapshot::Viewport) => return None,
        Some(SpatialPositionReferenceSnapshot::Anchor(id)) => arena.find_by_stable_id(id),
        Some(SpatialPositionReferenceSnapshot::LayoutParent(_)) | None => None,
    };
    // Without an anchor it hangs from its parent.
    let anchor = anchor.or_else(|| arena.parent_of(owner))?;
    let above = |key| std::iter::successors(arena.parent_of(key), |&key| arena.parent_of(key));
    let around_anchor: FxHashSet<_> = above(anchor).collect();
    above(owner).find(|key| around_anchor.contains(key))
}

impl ClipGeometry {
    pub(crate) fn is_owner_local(self) -> bool {
        matches!(self, Self::OwnerLocal(_))
    }

    /// The viewport scissor of a placed clip.
    pub(crate) fn viewport_scissor(self) -> Option<[u32; 4]> {
        match self {
            Self::Viewport(scissor) => Some(scissor),
            Self::OwnerLocal(_) => None,
        }
    }

    /// Places an owner-local clip whose owner's layout origin is at `origin`
    /// in viewport space. Viewport clips are already placed.
    pub(crate) fn placed_at(self, origin: Vec2) -> Option<Self> {
        match self {
            Self::Viewport(_) => Some(self),
            Self::OwnerLocal(rect) => logical_scissor_for_clip_rect(Rect {
                x: origin.x + rect.x,
                y: origin.y + rect.y,
                ..rect
            })
            .map(Self::Viewport),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ClipNode {
    pub(crate) owner: NodeKey,
    pub(crate) parent: Option<ClipNodeId>,
    pub(crate) geometry: ClipGeometry,
    pub(crate) behavior: ClipBehavior,
    /// Of a clip that replaces: the innermost owner around this one whose
    /// child mask still applies, with those around that one. The masks in
    /// between go with the clips it replaces.
    pub(crate) mask_scope: Option<NodeKey>,
    pub(crate) generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClipNodeSnapshot {
    pub(crate) id: ClipNodeId,
    pub(crate) owner: NodeKey,
    pub(crate) parent: Option<ClipNodeId>,
    pub(crate) geometry: ClipGeometry,
    pub(crate) behavior: ClipBehavior,
    /// Of a clip that replaces: the innermost owner around this one whose
    /// child mask still applies, with those around that one. The masks in
    /// between go with the clips it replaces.
    pub(crate) mask_scope: Option<NodeKey>,
    pub(crate) generation: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EffectNode {
    pub(crate) owner: NodeKey,
    pub(crate) parent: Option<EffectNodeId>,
    pub(crate) opacity: f32,
    pub(crate) generation: u64,
}

/// Arena-independent, owning copy of one effect-tree node. Opacity remains
/// baked into paint ops in M6B; this snapshot is strict identity/topology
/// evidence only and does not make the effect tree render authority.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EffectNodeSnapshot {
    pub(crate) id: EffectNodeId,
    pub(crate) owner: NodeKey,
    pub(crate) parent: Option<EffectNodeId>,
    pub(crate) opacity: f32,
    pub(crate) generation: u64,
}

impl PartialEq for EffectNodeSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.owner == other.owner
            && self.parent == other.parent
            && self.opacity.to_bits() == other.opacity.to_bits()
            && self.generation == other.generation
    }
}

impl Eq for EffectNodeSnapshot {}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ScrollNode {
    pub(crate) owner: NodeKey,
    pub(crate) parent: Option<ScrollNodeId>,
    pub(crate) offset: Vec2,
    /// Configured input/scrollbar axes, not a translation mask. Consumers
    /// must project the complete 2D `offset`.
    pub(crate) configured_axis: ScrollAxisSnapshot,
    /// Owner-local scrollport; the owner's contents clip is exactly this rect.
    pub(crate) viewport: Rect,
    pub(crate) content_size: Size,
    /// Owner-local layout extent at offset zero, not paint overflow or raster
    /// bounds.
    pub(crate) layout_content_bounds_at_zero: Rect,
    /// Owner-local scrollbar geometry.
    pub(crate) scrollbar_overlay: ScrollbarOverlayWitness,
    pub(crate) generation: u64,
}

/// One scrollbar axis: its track and thumb rects, if the axis is painted.
type ScrollbarTrackThumb = Option<(Rect, Rect)>;

/// Arena-independent, owning snapshot of one scroll node.
/// Configured axes remain interaction/scrollbar metadata only; consumers must
/// always preserve the complete two-dimensional baked offset. All rects are
/// in the owner's layout frame, so translating the owner leaves the snapshot
/// unchanged.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScrollNodeSnapshot {
    pub(crate) id: ScrollNodeId,
    pub(crate) owner: NodeKey,
    pub(crate) parent: Option<ScrollNodeId>,
    pub(crate) offset: Vec2,
    pub(crate) configured_axis: ScrollAxisSnapshot,
    pub(crate) viewport: Rect,
    pub(crate) content_size: Size,
    pub(crate) layout_content_bounds_at_zero: Rect,
    pub(crate) scrollbar_overlay: ScrollbarOverlayWitness,
    pub(crate) generation: u64,
}

impl PartialEq for ScrollNodeSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.eq_ignoring_scroll_position(other)
            && f32_bits_equal(self.offset.x, other.offset.x)
            && f32_bits_equal(self.offset.y, other.offset.y)
            && scrollbar_overlay_bits_equal(self.scrollbar_overlay, other.scrollbar_overlay)
            && self.generation == other.generation
    }
}

impl Eq for ScrollNodeSnapshot {}

impl ScrollNodeSnapshot {
    /// Equality apart from where the contents are scrolled to, the
    /// scrollbar that shows it and the generation counting such changes.
    pub(crate) fn eq_ignoring_scroll_position(&self, other: &Self) -> bool {
        self.id == other.id
            && self.owner == other.owner
            && self.parent == other.parent
            && self.configured_axis == other.configured_axis
            && rect_bits_equal(self.viewport, other.viewport)
            && f32_bits_equal(self.content_size.width, other.content_size.width)
            && f32_bits_equal(self.content_size.height, other.content_size.height)
            && rect_bits_equal(
                self.layout_content_bounds_at_zero,
                other.layout_content_bounds_at_zero,
            )
    }

    /// Canonical vertical and horizontal track/thumb pairs for this node's
    /// axes, extents and offset in a scrollport at `viewport`.
    fn canonical_scrollbar_geometry(
        self,
        viewport: Rect,
    ) -> (ScrollbarTrackThumb, ScrollbarTrackThumb) {
        let can_scroll_x = matches!(
            self.configured_axis,
            ScrollAxisSnapshot::Horizontal | ScrollAxisSnapshot::Both
        ) && self.content_size.width > viewport.width;
        let can_scroll_y = matches!(
            self.configured_axis,
            ScrollAxisSnapshot::Vertical | ScrollAxisSnapshot::Both
        ) && self.content_size.height > viewport.height;
        let vertical = can_scroll_y
            .then(|| {
                canonical_vertical_scrollbar_geometry(
                    viewport,
                    self.content_size.height,
                    self.offset.y,
                    can_scroll_x,
                )
            })
            .flatten();
        let horizontal = can_scroll_x
            .then(|| {
                canonical_horizontal_scrollbar_geometry(
                    viewport,
                    self.content_size.width,
                    self.offset.x,
                    can_scroll_y,
                )
            })
            .flatten();
        (vertical, horizontal)
    }

    /// The scrollbar overlay with its owner's layout origin at `origin`.
    /// Recording still paints in viewport space; the geometry is rebuilt
    /// canonically from the placed scrollport rather than translated, so it is
    /// exactly the overlay the owner paints there.
    pub(crate) fn scrollbar_overlay_at(self, origin: [f32; 2]) -> ScrollbarOverlayWitness {
        let (vertical, horizontal) = self.canonical_scrollbar_geometry(Rect {
            x: origin[0] + self.viewport.x,
            y: origin[1] + self.viewport.y,
            ..self.viewport
        });
        ScrollbarOverlayWitness {
            vertical_track: vertical.map(|(track, _)| track),
            vertical_thumb: vertical.map(|(_, thumb)| thumb),
            horizontal_track: horizontal.map(|(track, _)| track),
            horizontal_thumb: horizontal.map(|(_, thumb)| thumb),
            ..self.scrollbar_overlay
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PropertyChangeFlags(u8);

impl PropertyChangeFlags {
    #[cfg(test)]
    pub(crate) const NONE: Self = Self(0);
    pub(crate) const TRANSFORM: Self = Self(1 << 0);
    pub(crate) const CLIP: Self = Self(1 << 1);
    pub(crate) const EFFECT: Self = Self(1 << 2);
    pub(crate) const SCROLL: Self = Self(1 << 3);
    pub(crate) const TOPOLOGY: Self = Self(1 << 4);
    pub(crate) const POSITION: Self = Self(1 << 5);
    pub(crate) const VISUAL_OFFSET: Self = Self(1 << 6);

    #[cfg(test)]
    pub(crate) const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Retained shadow property trees owned by the viewport compositor.
///
/// Transform nodes remain observational. Clip, effect opacity and scroll
/// nodes mirror each host's resolved clip, opacity and scroll contracts.
#[derive(Default)]
pub(crate) struct PropertyTrees {
    native_subtrees: incremental::NativeSubtrees,
    prune_proof: Option<incremental::PruneProof>,
    /// The topology a complete sync walked without reaching any node twice.
    walked_topology: Option<incremental::Topology>,
    /// The arena's mutation clock when the last sync began.
    synced_clock: u64,
    /// The arena's move clock when the last sync began.
    synced_move_clock: u64,
    /// During a sync over an unchanged topology: for each parent, the
    /// children whose subtrees changed or moved since the last sync began.
    changed_children: Option<FxHashMap<NodeKey, Vec<NodeKey>>>,
    recent_write_query: std::cell::RefCell<Option<observed_map::WriteQuery>>,
    pub(crate) observed_nodes: usize,
    pub(crate) replayed_nodes: usize,
    pub(crate) transforms: observed_map::ObservedMap<TransformNodeId, TransformNode>,
    pub(crate) layout_positions:
        observed_map::ObservedMap<LayoutPositionNodeId, LayoutPositionNode>,
    pub(crate) visual_offsets: observed_map::ObservedMap<VisualOffsetNodeId, VisualOffsetNode>,
    pub(crate) snaps: observed_map::ObservedMap<SnapNodeId, SnapNode>,
    /// The owners whose snap points are relative to the viewport, so that
    /// they change with every move of the owner.
    viewport_snaps: FxHashSet<NodeKey>,
    pub(crate) clips: observed_map::ObservedMap<ClipNodeId, ClipNode>,
    pub(crate) effects: observed_map::ObservedMap<EffectNodeId, EffectNode>,
    pub(crate) scrolls: observed_map::ObservedMap<ScrollNodeId, ScrollNode>,
    // Rebuilt every sync from live observations, not inferred from an absent
    // ScrollNode (which could instead mean an invalid/missing contract).
    inactive_scroll_owners: FxHashSet<NodeKey>,
    transform_generations: observed_map::ObservedMap<TransformNodeId, u64>,
    local_transform_generations: NodeMap<TransformNodeId, u64>,
    layout_position_generations: NodeMap<LayoutPositionNodeId, u64>,
    visual_offset_generations: NodeMap<VisualOffsetNodeId, u64>,
    clip_generations: NodeMap<ClipNodeId, u64>,
    effect_generations: observed_map::ObservedMap<EffectNodeId, u64>,
    scroll_generations: observed_map::ObservedMap<ScrollNodeId, u64>,
    pub(crate) states: observed_map::ObservedMap<NodeKey, NodePropertyState>,
    pub(crate) changes: NodeMap<NodeKey, PropertyChangeFlags>,
    pub(crate) validation_errors: Vec<PropertyTreeValidationError>,
    pub(crate) spatial_validation_errors: Vec<SpatialTreeValidationError>,
    pub(crate) epoch: u64,
    /// The logical viewport size, which bounds the clip of a host deferred to
    /// the root viewport that reports none of its own.
    viewport_size: Option<[f32; 2]>,
}

mod incremental;
pub(crate) mod observed_map;
mod snaps;
pub(crate) use observed_map::{GenerationStoreStamp, PropertyStoreStamp};

impl PropertyTrees {
    pub(crate) fn set_viewport_size(&mut self, size: [f32; 2]) {
        self.viewport_size = Some(size);
    }

    /// The clip of a host deferred to the root viewport that reports none
    /// of its own: deferral escapes every ancestor clip for the viewport's.
    fn deferred_viewport_clip(
        &self,
        element: &dyn crate::view::base_component::ElementTrait,
    ) -> Option<ClipGeometry> {
        let [width, height] = self.viewport_size?;
        if !element.is_deferred_to_root_viewport_render() {
            return None;
        }
        crate::view::base_component::exact_logical_scissor_for_rect(Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        })
        .map(ClipGeometry::Viewport)
    }

    #[cfg(test)]
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    pub(super) fn transform_generation_for_owner(&self, owner: NodeKey) -> Option<u64> {
        self.transform_generations
            .get(&TransformNodeId(owner))
            .copied()
    }

    pub(crate) fn transform_snapshot_for(
        &self,
        id: TransformNodeId,
    ) -> Option<TransformNodeSnapshot> {
        let node = self.transforms.get(&id)?;
        Some(TransformNodeSnapshot {
            id,
            owner: node.owner,
            parent: node.parent,
            local_matrix: node.local_matrix,
            local_origin: node.local_origin,
            local_generation: node.local_generation,
            generation: node.generation,
        })
    }

    pub(crate) fn layout_position_snapshot_for(
        &self,
        id: LayoutPositionNodeId,
    ) -> Option<LayoutPositionNodeSnapshot> {
        let node = self.layout_positions.get(&id)?;
        Some(LayoutPositionNodeSnapshot {
            id,
            owner: node.owner,
            reference: node.reference,
            reference_scroll: node.reference_scroll,
            translation_at_scroll_zero: node.translation_at_scroll_zero,
            child_reference_offset_at_scroll_zero: node.child_reference_offset_at_scroll_zero,
            generation: node.generation,
        })
    }

    pub(crate) fn visual_offset_snapshot_for(
        &self,
        id: VisualOffsetNodeId,
    ) -> Option<VisualOffsetNodeSnapshot> {
        let node = self.visual_offsets.get(&id)?;
        Some(VisualOffsetNodeSnapshot {
            id,
            owner: node.owner,
            parent: node.parent,
            offset: node.offset,
            generation: node.generation,
        })
    }

    #[cfg(test)]
    pub(crate) fn transform_snapshot_chain_for(
        &self,
        leaf: Option<TransformNodeId>,
    ) -> Option<Vec<TransformNodeSnapshot>> {
        let mut snapshots = Vec::new();
        let mut seen = FxHashSet::default();
        let mut cursor = leaf;
        while let Some(id) = cursor {
            if !seen.insert(id) {
                return None;
            }
            let snapshot = self.transform_snapshot_for(id)?;
            cursor = snapshot.parent;
            snapshots.push(snapshot);
        }
        Some(snapshots)
    }

    #[cfg(test)]
    pub(crate) fn layout_position_snapshot_chain_for(
        &self,
        leaf: Option<LayoutPositionNodeId>,
    ) -> Option<Vec<LayoutPositionNodeSnapshot>> {
        let mut snapshots = Vec::new();
        let mut seen = FxHashSet::default();
        let mut cursor = leaf;
        while let Some(id) = cursor {
            if !seen.insert(id) {
                return None;
            }
            let snapshot = self.layout_position_snapshot_for(id)?;
            cursor = match snapshot.reference {
                SpatialPositionReference::Viewport
                | SpatialPositionReference::LayoutParent(None) => None,
                SpatialPositionReference::LayoutParent(Some(parent))
                | SpatialPositionReference::Anchor(parent) => Some(LayoutPositionNodeId(parent)),
            };
            snapshots.push(snapshot);
        }
        Some(snapshots)
    }

    #[cfg(test)]
    pub(crate) fn visual_offset_snapshot_chain_for(
        &self,
        leaf: Option<VisualOffsetNodeId>,
    ) -> Option<Vec<VisualOffsetNodeSnapshot>> {
        let mut snapshots = Vec::new();
        let mut seen = FxHashSet::default();
        let mut cursor = leaf;
        while let Some(id) = cursor {
            if !seen.insert(id) {
                return None;
            }
            let snapshot = self.visual_offset_snapshot_for(id)?;
            cursor = snapshot.parent;
            snapshots.push(snapshot);
        }
        Some(snapshots)
    }

    pub(super) fn scroll_generation_for_owner(&self, owner: NodeKey) -> Option<u64> {
        self.scroll_generations.get(&ScrollNodeId(owner)).copied()
    }

    pub(crate) fn scroll_snapshot_for(&self, id: ScrollNodeId) -> Option<ScrollNodeSnapshot> {
        let node = self.scrolls.get(&id)?;
        Some(ScrollNodeSnapshot {
            id,
            owner: node.owner,
            parent: node.parent,
            offset: node.offset,
            configured_axis: node.configured_axis,
            viewport: node.viewport,
            content_size: node.content_size,
            layout_content_bounds_at_zero: node.layout_content_bounds_at_zero,
            scrollbar_overlay: node.scrollbar_overlay,
            generation: node.generation,
        })
    }

    #[cfg(test)]
    pub(crate) fn scroll_snapshot_chain_for(
        &self,
        leaf: Option<ScrollNodeId>,
    ) -> Option<Vec<ScrollNodeSnapshot>> {
        let mut snapshots = Vec::new();
        let mut seen = FxHashSet::default();
        let mut cursor = leaf;
        while let Some(id) = cursor {
            if !seen.insert(id) {
                return None;
            }
            let snapshot = self.scroll_snapshot_for(id)?;
            cursor = snapshot.parent;
            snapshots.push(snapshot);
        }
        Some(snapshots)
    }

    pub(crate) fn paint_state_for(&self, owner: NodeKey) -> Option<PropertyTreeState> {
        self.states.get(&owner).map(|state| state.paint)
    }

    pub(crate) fn authoritative_self_clip_for_owner(
        &self,
        owner: NodeKey,
        properties: PropertyTreeState,
    ) -> Option<ClipNodeId> {
        let id = ClipNodeId {
            owner,
            role: ClipNodeRole::SelfClip,
        };
        (properties.clip == Some(id)
            && self.clips.get(&id).is_some_and(|clip| {
                clip.owner == owner
                    && clip.behavior == ClipBehavior::Replace
                    && clip.generation != 0
            }))
        .then_some(id)
    }

    pub(crate) fn node_state_for(&self, owner: NodeKey) -> Option<NodePropertyState> {
        self.states.get(&owner).copied()
    }

    pub(crate) fn clip_node_snapshot_for(&self, id: ClipNodeId) -> Option<ClipNodeSnapshot> {
        let node = self.clips.get(&id)?;
        Some(ClipNodeSnapshot {
            id,
            owner: node.owner,
            parent: node.parent,
            geometry: node.geometry,
            behavior: node.behavior,
            mask_scope: node.mask_scope,
            generation: node.generation,
        })
    }

    pub(crate) fn effect_node_snapshot_for(&self, id: EffectNodeId) -> Option<EffectNodeSnapshot> {
        let node = self.effects.get(&id)?;
        Some(EffectNodeSnapshot {
            id,
            owner: node.owner,
            parent: node.parent,
            opacity: node.opacity,
            generation: node.generation,
        })
    }

    pub(crate) fn clip_snapshot_for(
        &self,
        leaf: Option<ClipNodeId>,
    ) -> Option<Vec<ClipNodeSnapshot>> {
        let mut snapshots = Vec::new();
        let mut seen = FxHashSet::default();
        let mut cursor = leaf;
        while let Some(id) = cursor {
            if !seen.insert(id) {
                return None;
            }
            let snapshot = self.clip_node_snapshot_for(id)?;
            cursor = snapshot.parent;
            snapshots.push(snapshot);
        }
        Some(snapshots)
    }

    pub(crate) fn sync(&mut self, arena: &NodeArena, roots: &[NodeKey]) {
        self.native_subtrees.begin(arena, roots);
        self.observed_nodes = 0;
        self.replayed_nodes = 0;
        self.epoch = self.epoch.wrapping_add(1);
        self.changes.clear();
        self.validation_errors.clear();
        self.spatial_validation_errors.clear();
        let since = std::mem::replace(&mut self.synced_clock, arena.mutation_clock());
        let moved_since = std::mem::replace(&mut self.synced_move_clock, arena.move_clock());
        // Over an unchanged topology the walk reaches the nodes it reached
        // last time, so no node can go unseen and none needs recording, and
        // the inactive scroll owners it does not visit stay as they were.
        let topology = incremental::Topology::observe(arena, roots);
        if self.walked_topology.as_ref() == Some(&topology) {
            self.changed_children = arena
                .property_nodes_since(since)
                .zip(arena.moved_nodes_since(moved_since))
                .map(|(mut changed, moved)| {
                    changed.extend(moved);
                    changed_children(arena, changed)
                });
            for &root in roots {
                self.sync_subtree(arena, root, PropertyTreeState::default(), true, None, true);
            }
            self.changed_children = None;
            self.sync_viewport_snaps(arena);
            return;
        }
        self.inactive_scroll_owners.clear();
        let mut seen = FxHashSet::default();
        let mut revisited = false;
        for &root in roots {
            self.sync_subtree(
                arena,
                root,
                PropertyTreeState::default(),
                true,
                Some((&mut seen, &mut revisited)),
                true,
            );
        }
        let same_coverage = self.prune_unseen(arena, &seen);
        if !same_coverage {
            self.native_subtrees.finish(&seen, true);
        }
        self.walked_topology = (!revisited).then_some(topology);
        self.sync_viewport_snaps(arena);
    }

    fn sync_subtree(
        &mut self,
        arena: &NodeArena,
        key: NodeKey,
        inherited: PropertyTreeState,
        is_frame_root: bool,
        mut seen: Option<(&mut FxHashSet<NodeKey>, &mut bool)>,
        ancestors_tracked: bool,
    ) -> bool {
        if !arena.contains_key(key) {
            return false;
        }
        if let Some((seen, revisited)) = seen.as_mut()
            && !seen.insert(key)
        {
            **revisited = true;
            return false;
        }
        let Some(node) = arena.get(key) else {
            return false;
        };
        let boundary = ancestors_tracked
            .then(|| incremental::BoundaryInputs::observe(self, arena, key, &node, is_frame_root))
            .flatten();
        let subtree_revision = arena.subtree_property_revision(key);
        // An own move below `key` changes a spatial edge without mutating.
        let subtree_moves = arena.subtree_move_revision(key);
        if let Some(boundary) = boundary {
            match self.native_subtrees.replay(
                key,
                subtree_revision,
                subtree_moves,
                boundary,
                inherited,
                is_frame_root,
                seen.as_mut().map(|(seen, _)| &mut **seen),
                &mut self.inactive_scroll_owners,
            ) {
                Some(incremental::Replay::Unchanged(members)) => {
                    self.replayed_nodes += members;
                    return true;
                }
                Some(incremental::Replay::Moved) => {
                    // A transform or an effect that came or went is a
                    // mutation, so a stored subtree that only moved keeps
                    // these nodes and the parents they hang from.
                    let local_transform = node.element.compositor_local_transform_snapshot();
                    let transform_parent = self
                        .transforms
                        .get(&TransformNodeId(key))
                        .map(|transform| transform.parent);
                    let opacity = effect_opacity(node.element.as_ref());
                    let effect_parent = self
                        .effects
                        .get(&EffectNodeId(key))
                        .map(|effect| effect.parent);
                    if local_transform.is_some() == transform_parent.is_some()
                        && opacity.is_some() == effect_parent.is_some()
                        && let Some(walk) = self.moved_subtree_walk(arena, key)
                    {
                        let transform = local_transform.zip(transform_parent);
                        let effect = opacity.zip(effect_parent);
                        return self.sync_moved_subtree(arena, key, node, transform, effect, walk);
                    }
                }
                None => {}
            }
        }
        self.observed_nodes += 1;
        let errors_before = (
            self.validation_errors.len(),
            self.spatial_validation_errors.len(),
        );
        let tracked =
            ancestors_tracked && incremental::native_inputs_are_tracked(arena, key, &node);

        self.sync_spatial_nodes(arena, key, node.element.as_ref());
        let layout_position = self
            .layout_positions
            .contains_key(&LayoutPositionNodeId(key))
            .then_some(LayoutPositionNodeId(key))
            .or(inherited.layout_position);
        let visual_offset = self
            .visual_offsets
            .contains_key(&VisualOffsetNodeId(key))
            .then_some(VisualOffsetNodeId(key))
            .or(inherited.visual_offset);

        let transform = self.sync_transform_node(
            key,
            node.element.compositor_local_transform_snapshot(),
            node.element.has_retained_transform_surface(),
            inherited.transform,
        );

        let properties = node.element.retained_paint_properties();
        self.inactive_scroll_owners.remove(&key);
        let scroll_snapshot = if properties.is_scroll_container {
            match node.element.scroll_geometry_observation(key, arena) {
                ScrollGeometryObservation::Exact(snapshot)
                    if scroll_geometry_snapshot_is_valid(snapshot) =>
                {
                    Some(snapshot)
                }
                ScrollGeometryObservation::Exact(_) => {
                    self.validation_errors.push(
                        PropertyTreeValidationError::InvalidScrollGeometrySnapshot(key),
                    );
                    None
                }
                ScrollGeometryObservation::Unsupported => {
                    self.validation_errors
                        .push(PropertyTreeValidationError::ScrollContractUnavailable(key));
                    None
                }
                ScrollGeometryObservation::Inactive => {
                    self.inactive_scroll_owners.insert(key);
                    None
                }
            }
        } else {
            None
        };
        let effect =
            self.sync_effect_node(key, effect_opacity(node.element.as_ref()), inherited.effect);

        let clip = if let Some(boundary) = boundary {
            boundary.self_clip
        } else {
            node.element
                .exact_retained_self_clip_geometry(key, arena, is_frame_root)
                .or_else(|| {
                    node.element
                        .exact_generic_subtree_self_clip_geometry(key, arena, is_frame_root)
                })
                .or_else(|| self.deferred_viewport_clip(node.element.as_ref()))
        };
        let clip = if let Some(geometry) = clip {
            let id = ClipNodeId {
                owner: key,
                role: ClipNodeRole::SelfClip,
            };
            // What is deferred to the root viewport escapes every clip around
            // it. Only without a parent does its clip say so.
            let parent = inherited
                .clip
                .filter(|_| !node.element.is_deferred_to_root_viewport_render());
            let mask_scope = match boundary {
                Some(boundary) => boundary.mask_scope,
                None => mask_scope(arena, key, node.element.as_ref(), Some(geometry)),
            };
            let previous = self.clips.get(&id).copied();
            let parent_changed = previous.is_some_and(|node| node.parent != parent);
            let changed = previous.is_none_or(|node| {
                parent_changed
                    || node.geometry != geometry
                    || node.behavior != ClipBehavior::Replace
                    || node.mask_scope != mask_scope
            });
            let generation = if changed {
                self.bump_clip_generation(id)
            } else {
                previous
                    .map(|node| node.generation)
                    .unwrap_or_else(|| self.bump_clip_generation(id))
            };
            if changed || previous.is_some_and(|node| node.owner != key) {
                self.clips.insert(
                    id,
                    ClipNode {
                        owner: key,
                        parent,
                        geometry,
                        behavior: ClipBehavior::Replace,
                        mask_scope,
                        generation,
                    },
                );
            }
            if changed {
                self.mark_change(key, PropertyChangeFlags::CLIP);
            }
            if previous.is_none() || parent_changed {
                self.mark_change(key, PropertyChangeFlags::TOPOLOGY);
            }
            Some(id)
        } else {
            let id = ClipNodeId {
                owner: key,
                role: ClipNodeRole::SelfClip,
            };
            if self.clips.remove(&id).is_some() {
                self.bump_clip_generation(id);
                self.mark_change(
                    key,
                    PropertyChangeFlags::CLIP.union(PropertyChangeFlags::TOPOLOGY),
                );
            }
            inherited.clip
        };

        let paint = PropertyTreeState {
            transform,
            clip,
            effect,
            layout_position,
            visual_offset,
            ..inherited
        };
        let parent = arena.parent_of(key).filter(|_| !is_frame_root);
        self.sync_snap_node(arena, key, node.element.as_ref(), parent, layout_position);
        // A declared scroll container is atomic: its clip comes only from the
        // same validated owning snapshot as its scroll node. Never combine a
        // malformed/missing scroll snapshot with the generic clip hook.
        let contents_clip = if properties.is_scroll_container {
            scroll_snapshot.map(|snapshot| ClipGeometry::OwnerLocal(snapshot.scrollport_rect))
        } else {
            node.element.contents_clip_geometry()
        };
        let contents_clip = if let Some(geometry) = contents_clip {
            let id = ClipNodeId {
                owner: key,
                role: ClipNodeRole::ContentsClip,
            };
            let previous = self.clips.get(&id).copied();
            let parent_changed = previous.is_some_and(|node| node.parent != paint.clip);
            let changed = previous.is_none_or(|node| {
                parent_changed
                    || node.geometry != geometry
                    || node.behavior != ClipBehavior::Intersect
            });
            let generation = if changed {
                self.bump_clip_generation(id)
            } else {
                previous
                    .map(|node| node.generation)
                    .unwrap_or_else(|| self.bump_clip_generation(id))
            };
            if changed || previous.is_some_and(|node| node.owner != key) {
                self.clips.insert(
                    id,
                    ClipNode {
                        owner: key,
                        parent: paint.clip,
                        geometry,
                        behavior: ClipBehavior::Intersect,
                        mask_scope: None,
                        generation,
                    },
                );
            }
            if changed {
                self.mark_change(key, PropertyChangeFlags::CLIP);
            }
            if previous.is_none() || parent_changed {
                self.mark_change(key, PropertyChangeFlags::TOPOLOGY);
            }
            Some(id)
        } else {
            let id = ClipNodeId {
                owner: key,
                role: ClipNodeRole::ContentsClip,
            };
            if self.clips.remove(&id).is_some() {
                self.bump_clip_generation(id);
                self.mark_change(
                    key,
                    PropertyChangeFlags::CLIP.union(PropertyChangeFlags::TOPOLOGY),
                );
            }
            paint.clip
        };
        let scroll = if let Some(snapshot) = scroll_snapshot {
            let id = ScrollNodeId(key);
            let offset = Vec2::from_array(snapshot.offset);
            let prior = self.scrolls.get(&id).copied();
            let parent_changed = prior.is_some_and(|previous| previous.parent != inherited.scroll);
            let changed = prior.is_none_or(|previous| {
                parent_changed || !scroll_node_payload_equal(previous, snapshot)
            });
            let generation = if changed {
                self.bump_scroll_generation(id)
            } else {
                prior
                    .map(|node| node.generation)
                    .unwrap_or_else(|| self.bump_scroll_generation(id))
            };
            if changed || prior.is_some_and(|node| node.owner != key) {
                self.scrolls.insert(
                    id,
                    ScrollNode {
                        owner: key,
                        parent: inherited.scroll,
                        offset,
                        configured_axis: snapshot.configured_axis,
                        viewport: snapshot.scrollport_rect,
                        content_size: Size {
                            width: snapshot.content_size[0],
                            height: snapshot.content_size[1],
                        },
                        layout_content_bounds_at_zero: snapshot.layout_content_bounds_at_zero,
                        scrollbar_overlay: snapshot.scrollbar_overlay,
                        generation,
                    },
                );
            }
            if changed {
                self.mark_change(key, PropertyChangeFlags::SCROLL);
            }
            if parent_changed {
                self.mark_change(key, PropertyChangeFlags::TOPOLOGY);
            }
            Some(id)
        } else {
            if self.scrolls.remove(&ScrollNodeId(key)).is_some() {
                self.bump_scroll_generation(ScrollNodeId(key));
                self.mark_change(
                    key,
                    PropertyChangeFlags::SCROLL.union(PropertyChangeFlags::TOPOLOGY),
                );
            }
            inherited.scroll
        };
        let descendants = PropertyTreeState {
            clip: contents_clip,
            scroll,
            ..paint
        };
        let next_state = NodePropertyState { paint, descendants };
        if self
            .states
            .get(&key)
            .is_none_or(|previous| *previous != next_state)
        {
            self.mark_change(key, PropertyChangeFlags::TOPOLOGY);
            self.states.insert(key, next_state);
        }

        let local_boundary = node.element.retained_absolute_clip_mode_witness(key, arena)
            == crate::view::base_component::RetainedAbsoluteClipModeWitness::Normal;
        let children: std::sync::Arc<[NodeKey]> = match self.native_subtrees.children(key) {
            Some(old) if seen.is_none() => old,
            _ => node.children().into(),
        };
        drop(node);
        // Every child's boundary observes this same parent scroll.
        let reference_scroll = (!children.is_empty())
            .then(|| self.spatial_parent_scroll(arena, key))
            .flatten();
        let (children_complete, len) = self.sync_children(
            arena,
            key,
            &children,
            descendants,
            reference_scroll,
            seen.as_mut()
                .map(|(seen, revisited)| (&mut **seen, &mut **revisited)),
            tracked,
        );
        let complete = tracked && children_complete;
        if complete
            && errors_before
                == (
                    self.validation_errors.len(),
                    self.spatial_validation_errors.len(),
                )
            && subtree_revision.is_some()
            && subtree_revision == arena.subtree_property_revision(key)
            && subtree_moves.is_some()
            && subtree_moves == arena.subtree_move_revision(key)
        {
            self.native_subtrees.store(
                key,
                subtree_revision.unwrap(),
                subtree_moves.unwrap(),
                boundary.expect("complete native subtree has boundary observations"),
                inherited,
                is_frame_root,
                children,
                self.inactive_scroll_owners.contains(&key),
                local_boundary,
                len,
            );
            true
        } else {
            self.native_subtrees.remove(key);
            false
        }
    }

    /// Writes `key`'s transform node under `parent` from its local snapshot
    /// and returns the transform its descendants inherit. Only a new node,
    /// a new parent or a removal advances the generation, which observers
    /// of recorded paint compare: a new matrix or origin is composition
    /// state and advances the local generation alone.
    fn sync_transform_node(
        &mut self,
        key: NodeKey,
        local_snapshot: Option<crate::view::base_component::LocalTransformSnapshot>,
        has_surface: bool,
        parent: Option<TransformNodeId>,
    ) -> Option<TransformNodeId> {
        let id = TransformNodeId(key);
        let Some(local_snapshot) = local_snapshot else {
            if has_surface {
                self.spatial_validation_errors
                    .push(SpatialTreeValidationError::MissingLocalTransform(key));
            }
            if self.transforms.remove(&id).is_some() {
                self.bump_transform_generation(id);
                self.mark_change(
                    key,
                    PropertyChangeFlags::TRANSFORM.union(PropertyChangeFlags::TOPOLOGY),
                );
            }
            return parent;
        };
        let previous = self.transforms.get(&id).copied();
        let parent_changed = previous.is_some_and(|node| node.parent != parent);
        let local_matrix = local_snapshot.to_cols_array();
        let local_origin = local_snapshot.origin();
        if local_matrix.iter().any(|value| !value.is_finite())
            || local_origin.iter().any(|value| !value.is_finite())
        {
            self.validation_errors
                .push(PropertyTreeValidationError::NonFiniteTransform(key));
            self.spatial_validation_errors
                .push(SpatialTreeValidationError::NonFiniteLocalTransform(key));
        }
        let local_changed = previous.is_none_or(|node| {
            !matrix_bits_equal(node.local_matrix, local_matrix)
                || !vec3_bits_equal(node.local_origin, local_origin)
        });
        let generation = match previous {
            Some(node) if !parent_changed => node.generation,
            _ => self.bump_transform_generation(id),
        };
        let local_generation = match previous {
            Some(node) if !local_changed => node.local_generation,
            _ => self.bump_local_transform_generation(id),
        };
        self.transforms.insert(
            id,
            TransformNode {
                owner: key,
                parent,
                local_matrix: Mat4::from_cols_array(&local_matrix),
                local_origin: glam::Vec3::from_array(local_origin),
                local_generation,
                generation,
            },
        );
        if parent_changed || local_changed {
            self.mark_change(key, PropertyChangeFlags::TRANSFORM);
            if previous.is_none() || parent_changed {
                self.mark_change(key, PropertyChangeFlags::TOPOLOGY);
            }
        }
        Some(id)
    }

    /// Writes `key`'s effect node under `parent`, or drops it when there is
    /// no `opacity`, and returns the effect its descendants inherit.
    fn sync_effect_node(
        &mut self,
        key: NodeKey,
        opacity: Option<f32>,
        parent: Option<EffectNodeId>,
    ) -> Option<EffectNodeId> {
        let id = EffectNodeId(key);
        let Some(opacity) = opacity else {
            if self.effects.remove(&id).is_some() {
                self.bump_effect_generation(id);
                self.mark_change(
                    key,
                    PropertyChangeFlags::EFFECT.union(PropertyChangeFlags::TOPOLOGY),
                );
            }
            return parent;
        };
        let previous = self.effects.get(&id).copied();
        let parent_changed = previous.is_some_and(|node| node.parent != parent);
        let changed = previous.is_none_or(|previous| {
            parent_changed || previous.opacity.to_bits() != opacity.to_bits()
        });
        let generation = match previous {
            Some(node) if !changed => node.generation,
            _ => self.bump_effect_generation(id),
        };
        if changed || previous.is_some_and(|node| node.owner != key) {
            self.effects.insert(
                id,
                EffectNode {
                    owner: key,
                    parent,
                    opacity,
                    generation,
                },
            );
        }
        if changed {
            self.mark_change(key, PropertyChangeFlags::EFFECT);
            if previous.is_none() || parent_changed {
                self.mark_change(key, PropertyChangeFlags::TOPOLOGY);
            }
        }
        Some(id)
    }

    /// For a stored subtree in which only nodes moved: its children, and
    /// what `key` hands them and their reference scroll when it has
    /// children. None when the stored walk does not cover the children.
    fn moved_subtree_walk(&self, arena: &NodeArena, key: NodeKey) -> Option<MovedSubtreeWalk> {
        let children = self.native_subtrees.children(key)?;
        if children.is_empty() {
            return Some((children, None));
        }
        let reference_scroll = self.spatial_parent_scroll(arena, key);
        let walk = self.native_subtrees.walk(key)?;
        (walk.reference_scroll == reference_scroll)
            .then(|| (children, Some((walk.descendants, reference_scroll))))
    }

    /// A stored subtree in which only nodes moved: `key` hands its children
    /// what it handed them when stored, so its own properties stand and only
    /// its spatial edges, its transform's matrix and origin, its opacity, and
    /// the children that moved or hold a move need a sync. `transform` is its
    /// local transform and the parent its stored node hangs from, and
    /// `effect` its opacity and that node's parent.
    fn sync_moved_subtree(
        &mut self,
        arena: &NodeArena,
        key: NodeKey,
        node: crate::view::node_arena::NodeGuard<'_>,
        transform: Option<(
            crate::view::base_component::LocalTransformSnapshot,
            Option<TransformNodeId>,
        )>,
        effect: Option<(f32, Option<EffectNodeId>)>,
        (children, walk): MovedSubtreeWalk,
    ) -> bool {
        let subtree_revision = arena.subtree_property_revision(key);
        let subtree_moves = arena.subtree_move_revision(key);
        self.observed_nodes += 1;
        let errors_before = (
            self.validation_errors.len(),
            self.spatial_validation_errors.len(),
        );
        self.sync_spatial_nodes(arena, key, node.element.as_ref());
        self.sync_moved_snap_node(arena, key, node.element.as_ref());
        drop(node);
        if let Some((local, parent)) = transform {
            self.sync_transform_node(key, Some(local), false, parent);
        }
        if let Some((opacity, parent)) = effect {
            self.sync_effect_node(key, Some(opacity), parent);
        }
        let (complete, len) = match walk {
            Some((descendants, reference_scroll)) => self.sync_children(
                arena,
                key,
                &children,
                descendants,
                reference_scroll,
                None,
                true,
            ),
            None => (true, 1),
        };
        if complete
            && errors_before
                == (
                    self.validation_errors.len(),
                    self.spatial_validation_errors.len(),
                )
            && self.native_subtrees.len(key) == Some(len)
            && subtree_revision == arena.subtree_property_revision(key)
            && let Some(moves) =
                subtree_moves.filter(|_| subtree_moves == arena.subtree_move_revision(key))
        {
            self.native_subtrees.record_moves(key, moves);
            true
        } else {
            self.native_subtrees.remove(key);
            false
        }
    }

    /// Syncs `key`'s children under `descendants` and records the walk when
    /// `tracked`. Returns whether every child stored or replayed its subtree,
    /// and the size of `key`'s subtree.
    #[allow(clippy::too_many_arguments)]
    fn sync_children(
        &mut self,
        arena: &NodeArena,
        key: NodeKey,
        children: &[NodeKey],
        descendants: PropertyTreeState,
        reference_scroll: Option<ScrollNodeId>,
        mut seen: Option<(&mut FxHashSet<NodeKey>, &mut bool)>,
        tracked: bool,
    ) -> (bool, usize) {
        let walks = tracked && !children.is_empty();
        let mut complete = true;
        let partial = (seen.is_none() && walks)
            .then(|| self.partial_child_visits(key, descendants, reference_scroll, children))
            .flatten();
        let (len, volatile) = if let Some((old_len, visits)) = partial {
            let mut len = old_len;
            let mut skipped = old_len.saturating_sub(1);
            for &child in &visits {
                let old_child = self.native_subtrees.len(child).unwrap_or(0);
                len = len.saturating_sub(old_child);
                skipped = skipped.saturating_sub(old_child);
                if !self.sync_subtree(arena, child, descendants, false, None, tracked) {
                    complete = false;
                }
                len += self.native_subtrees.len(child).unwrap_or(0);
            }
            self.replayed_nodes += skipped;
            let volatile = visits
                .into_iter()
                .filter(|&child| !self.native_subtrees.replays_locally(child))
                .collect();
            (len, volatile)
        } else {
            for &child in children.iter() {
                let seen = seen
                    .as_mut()
                    .map(|(seen, revisited)| (&mut **seen, &mut **revisited));
                if !self.sync_subtree(arena, child, descendants, false, seen, tracked) {
                    complete = false;
                }
            }
            let mut len = 1;
            let mut volatile = Vec::new();
            if walks {
                for &child in children.iter() {
                    match self.native_subtrees.stored(child) {
                        Some((child_len, true)) => len += child_len,
                        Some((child_len, false)) => {
                            len += child_len;
                            volatile.push(child);
                        }
                        None => volatile.push(child),
                    }
                }
            }
            (len, volatile.into_boxed_slice())
        };
        let walk = walks.then_some(incremental::ChildWalk {
            descendants,
            reference_scroll,
            volatile,
        });
        self.native_subtrees.record_walk(key, walk);
        (complete, len)
    }

    /// When `key` hands its children what it handed them on its last walk
    /// and this sync knows which of them changed since, the children that
    /// still need a visit, in child order, and the size `key`'s subtree had.
    fn partial_child_visits(
        &self,
        key: NodeKey,
        descendants: PropertyTreeState,
        reference_scroll: Option<ScrollNodeId>,
        children: &[NodeKey],
    ) -> Option<(usize, Vec<NodeKey>)> {
        let walk = self.native_subtrees.walk(key)?;
        if walk.descendants != descendants || walk.reference_scroll != reference_scroll {
            return None;
        }
        let len = self.native_subtrees.len(key)?;
        let changed = self.changed_children.as_ref()?.get(&key);
        let visits = changed.map_or(0, Vec::len) + walk.volatile.len();
        // Finding each one's position costs a pass over the children; past a
        // few, the full walk is as cheap.
        if visits > 32 {
            return None;
        }
        let mut visits = changed
            .into_iter()
            .flatten()
            .chain(walk.volatile.iter())
            .filter_map(|&child| {
                children
                    .iter()
                    .position(|&other| other == child)
                    .map(|index| (index, child))
            })
            .collect::<Vec<_>>();
        visits.sort_unstable();
        visits.dedup();
        Some((len, visits.into_iter().map(|(_, child)| child).collect()))
    }

    fn sync_spatial_nodes(
        &mut self,
        arena: &NodeArena,
        key: NodeKey,
        element: &dyn crate::view::base_component::ElementTrait,
    ) {
        let position_id = LayoutPositionNodeId(key);
        let visual_id = VisualOffsetNodeId(key);
        let Some(snapshot) = element.compositor_spatial_placement_snapshot() else {
            self.layout_positions.remove(&position_id);
            self.visual_offsets.remove(&visual_id);
            return;
        };

        let translation = snapshot.translation_at_scroll_zero();
        let viewport_translation = snapshot.viewport_translation_at_scroll_zero();
        let child_reference_offset = snapshot.child_reference_offset_at_scroll_zero();
        let visual_offset = snapshot.visual_offset();
        if translation
            .iter()
            .chain(viewport_translation.iter())
            .chain(child_reference_offset.iter())
            .chain(visual_offset.iter())
            .any(|value| !value.is_finite())
        {
            self.spatial_validation_errors
                .push(SpatialTreeValidationError::InvalidSpatialPlacement(key));
            self.layout_positions.remove(&position_id);
            self.visual_offsets.remove(&visual_id);
            return;
        }

        let reference = match snapshot.reference() {
            SpatialPositionReferenceSnapshot::Viewport => Some(SpatialPositionReference::Viewport),
            SpatialPositionReferenceSnapshot::LayoutParent(None) => {
                Some(SpatialPositionReference::LayoutParent(arena.parent_of(key)))
            }
            SpatialPositionReferenceSnapshot::LayoutParent(Some(stable_id)) => arena
                .find_by_stable_id(stable_id)
                .filter(|parent| Some(*parent) == arena.parent_of(key))
                .map(|parent| SpatialPositionReference::LayoutParent(Some(parent))),
            SpatialPositionReferenceSnapshot::Anchor(stable_id) => arena
                .find_by_stable_id(stable_id)
                .map(SpatialPositionReference::Anchor),
        };
        let Some(reference) = reference else {
            self.spatial_validation_errors
                .push(SpatialTreeValidationError::MissingSpatialReference(key));
            self.layout_positions.remove(&position_id);
            self.visual_offsets.remove(&visual_id);
            return;
        };

        let translation_at_scroll_zero = Vec2::from_array(match reference {
            SpatialPositionReference::LayoutParent(None) => viewport_translation,
            SpatialPositionReference::Viewport
            | SpatialPositionReference::LayoutParent(Some(_))
            | SpatialPositionReference::Anchor(_) => translation,
        });
        let child_reference_offset_at_scroll_zero = Vec2::from_array(child_reference_offset);
        let reference_scroll = match reference {
            SpatialPositionReference::LayoutParent(Some(parent)) => {
                self.spatial_parent_scroll(arena, parent)
            }
            SpatialPositionReference::Viewport
            | SpatialPositionReference::LayoutParent(None)
            | SpatialPositionReference::Anchor(_) => None,
        };
        let previous = self.layout_positions.get(&position_id).copied();
        let position_changed = previous.is_none_or(|previous| {
            previous.reference != reference
                || previous.reference_scroll != reference_scroll
                || !vec2_bits_equal(
                    previous.translation_at_scroll_zero,
                    translation_at_scroll_zero.to_array(),
                )
                || !vec2_bits_equal(
                    previous.child_reference_offset_at_scroll_zero,
                    child_reference_offset_at_scroll_zero.to_array(),
                )
        });
        let generation = if position_changed {
            self.bump_layout_position_generation(position_id)
        } else {
            previous
                .map(|node| node.generation)
                .unwrap_or_else(|| self.bump_layout_position_generation(position_id))
        };
        if position_changed || previous.is_some_and(|node| node.owner != key) {
            self.layout_positions.insert(
                position_id,
                LayoutPositionNode {
                    owner: key,
                    reference,
                    reference_scroll,
                    translation_at_scroll_zero,
                    child_reference_offset_at_scroll_zero,
                    generation,
                },
            );
        }
        if position_changed {
            self.mark_change(key, PropertyChangeFlags::POSITION);
        }

        let offset = Vec2::from_array(visual_offset);
        // Layout placement always receives the immediate arena parent's
        // cumulative visual offset, even when an absolute node selects a
        // viewport or named-anchor position reference. Keep that inheritance
        // distinct from the layout-position reference graph.
        let parent = self.spatial_visual_parent(arena, key);
        let previous = self.visual_offsets.get(&visual_id).copied();
        let visual_changed = previous.is_none_or(|previous| {
            previous.parent != parent || !vec2_bits_equal(previous.offset, offset.to_array())
        });
        let generation = if visual_changed {
            self.bump_visual_offset_generation(visual_id)
        } else {
            previous
                .map(|node| node.generation)
                .unwrap_or_else(|| self.bump_visual_offset_generation(visual_id))
        };
        if visual_changed || previous.is_some_and(|node| node.owner != key) {
            self.visual_offsets.insert(
                visual_id,
                VisualOffsetNode {
                    owner: key,
                    parent,
                    offset,
                    generation,
                },
            );
        }
        if visual_changed {
            self.mark_change(key, PropertyChangeFlags::VISUAL_OFFSET);
        }
    }

    fn spatial_parent_scroll(&self, arena: &NodeArena, parent: NodeKey) -> Option<ScrollNodeId> {
        let parent_node = arena.get(parent);
        let declared_scroll = parent_node
            .as_ref()
            .is_some_and(|node| node.element.retained_paint_properties().is_scroll_container);
        let applied_scroll = parent_node.as_ref().is_some_and(|node| {
            let (x, y) = node.element.get_scroll_offset();
            x.to_bits() != 0.0_f32.to_bits() || y.to_bits() != 0.0_f32.to_bits()
        });
        // Parent-first sync has resolved the current scroll observation. Invalid
        // contracts and nonzero offsets continue to require a scroll endpoint.
        ((declared_scroll && !self.inactive_scroll_owners.contains(&parent))
            || applied_scroll
            || self.scrolls.contains_key(&ScrollNodeId(parent)))
        .then_some(ScrollNodeId(parent))
    }

    fn spatial_visual_parent(&self, arena: &NodeArena, key: NodeKey) -> Option<VisualOffsetNodeId> {
        arena.parent_of(key).and_then(|parent| {
            #[cfg(test)]
            if !self
                .visual_offsets
                .contains_key(&VisualOffsetNodeId(parent))
            {
                return None;
            }
            Some(VisualOffsetNodeId(parent))
        })
    }

    fn mark_change(&mut self, key: NodeKey, flags: PropertyChangeFlags) {
        let current = self.changes.get_or_insert_with(key, || flags);
        *current = current.union(flags);
    }

    fn bump_effect_generation(&mut self, id: EffectNodeId) -> u64 {
        let generation = self.effect_generations.get_or_insert_with(id, || 0);
        *generation = generation.saturating_add(1);
        *generation
    }

    fn bump_transform_generation(&mut self, id: TransformNodeId) -> u64 {
        let generation = self.transform_generations.get_or_insert_with(id, || 0);
        *generation = generation.saturating_add(1);
        *generation
    }

    fn bump_local_transform_generation(&mut self, id: TransformNodeId) -> u64 {
        let generation = self
            .local_transform_generations
            .get_or_insert_with(id, || 0);
        *generation = generation.saturating_add(1);
        *generation
    }

    fn bump_layout_position_generation(&mut self, id: LayoutPositionNodeId) -> u64 {
        let generation = self
            .layout_position_generations
            .get_or_insert_with(id, || 0);
        *generation = generation.saturating_add(1);
        *generation
    }

    fn bump_visual_offset_generation(&mut self, id: VisualOffsetNodeId) -> u64 {
        let generation = self.visual_offset_generations.get_or_insert_with(id, || 0);
        *generation = generation.saturating_add(1);
        *generation
    }

    fn bump_clip_generation(&mut self, id: ClipNodeId) -> u64 {
        let generation = self.clip_generations.get_or_insert_with(id, || 0);
        *generation = generation.saturating_add(1);
        *generation
    }

    fn bump_scroll_generation(&mut self, id: ScrollNodeId) -> u64 {
        let generation = self.scroll_generations.get_or_insert_with(id, || 0);
        *generation = generation.saturating_add(1);
        *generation
    }

    fn prune_unseen(&mut self, arena: &NodeArena, seen: &FxHashSet<NodeKey>) -> bool {
        let previous = self.prune_proof.take();
        let same_coverage = previous.as_ref().is_some_and(|old| old.seen == *seen);
        let writes = previous
            .as_ref()
            .filter(|_| same_coverage)
            .and_then(|old| self.property_writes_since(&old.stamp));
        if let Some(writes) = writes {
            // The complete live owner set is identical and all older stores
            // were pruned. Only a subsequently written key can now be unseen.
            // Raw map edits participate in the same history; losing any map's
            // proof takes the original complete sweep below.
            for &owner in writes.iter().filter(|owner| !seen.contains(owner)) {
                self.transforms.remove(&TransformNodeId(owner));
                self.layout_positions.remove(&LayoutPositionNodeId(owner));
                self.visual_offsets.remove(&VisualOffsetNodeId(owner));
                self.snaps.remove(&SnapNodeId(owner));
                for role in [ClipNodeRole::SelfClip, ClipNodeRole::ContentsClip] {
                    self.clips.remove(&ClipNodeId { owner, role });
                }
                self.effects.remove(&EffectNodeId(owner));
                self.scrolls.remove(&ScrollNodeId(owner));
                self.states.remove(&owner);
            }
        } else {
            self.transforms.retain(|id, _| seen.contains(&id.0));
            self.layout_positions.retain(|id, _| seen.contains(&id.0));
            self.visual_offsets.retain(|id, _| seen.contains(&id.0));
            self.snaps.retain(|id, _| seen.contains(&id.0));
            self.clips.retain(|id, _| seen.contains(&id.owner));
            self.effects.retain(|id, _| seen.contains(&id.0));
            self.scrolls.retain(|id, _| seen.contains(&id.0));
            self.states.retain(|key, _| seen.contains(key));
        }
        // Active property state follows the current roots, but tombstone
        // counters follow the owner's generational arena lifetime. A node can
        // temporarily leave the active root set and later reattach with the
        // same NodeKey; its generations must remain monotonic across that gap.
        self.transform_generations
            .retain(|id, _| arena.contains_key(id.0));
        self.local_transform_generations
            .retain(|id, _| arena.contains_key(id.0));
        self.layout_position_generations
            .retain(|id, _| arena.contains_key(id.0));
        self.visual_offset_generations
            .retain(|id, _| arena.contains_key(id.0));
        self.effect_generations
            .retain(|id, _| arena.contains_key(id.0));
        self.clip_generations
            .retain(|id, _| arena.contains_key(id.owner));
        self.scroll_generations
            .retain(|id, _| arena.contains_key(id.0));
        self.prune_proof = Some(incremental::PruneProof {
            seen: if same_coverage {
                previous.unwrap().seen
            } else {
                seen.clone()
            },
            stamp: self.property_store_stamp(),
        });
        same_coverage
    }

    /// Final observed changes survive layout's consumption of LAYOUT/PLACE.
    /// These are work-selection hints, not evidence that an absent flag proves
    /// a complete native command payload or a resident GPU allocation valid.
    #[cfg(test)]
    pub(crate) fn changes_for(&self, key: NodeKey) -> PropertyChangeFlags {
        self.changes
            .get(&key)
            .copied()
            .unwrap_or(PropertyChangeFlags::NONE)
    }
}

/// The opacity `element`'s effect node holds, or None while it has none.
/// Adding or removing the node records everything inside again, so it stays
/// while the opacity is on its way.
pub(crate) fn effect_opacity(
    element: &dyn crate::view::base_component::ElementTrait,
) -> Option<f32> {
    let opacity = element.retained_paint_properties().opacity.clamp(0.0, 1.0);
    let is_opaque = opacity.to_bits() == 1.0_f32.to_bits();
    (!is_opaque || element.opacity_is_animating()).then_some(opacity)
}

/// A moved subtree's children and, when it has any, what their parent hands
/// them and their reference scroll.
type MovedSubtreeWalk = (
    std::sync::Arc<[NodeKey]>,
    Option<(PropertyTreeState, Option<ScrollNodeId>)>,
);

/// For each parent of a mutated or moved node or of its ancestors, those of
/// its children.
fn changed_children(arena: &NodeArena, mutated: Vec<NodeKey>) -> FxHashMap<NodeKey, Vec<NodeKey>> {
    let mut changed = FxHashMap::<NodeKey, Vec<NodeKey>>::default();
    let mut reached = FxHashSet::with_capacity_and_hasher(mutated.len(), Default::default());
    for mut child in mutated {
        while reached.insert(child) {
            let Some(parent) = arena.parent_of(child) else {
                break;
            };
            changed.entry(parent).or_default().push(child);
            child = parent;
        }
    }
    changed
}

fn matrix_bits_equal(matrix: Mat4, snapshot: [f32; 16]) -> bool {
    matrix
        .to_cols_array()
        .into_iter()
        .zip(snapshot)
        .all(|(left, right)| left.to_bits() == right.to_bits())
}

fn vec2_bits_equal(vector: Vec2, snapshot: [f32; 2]) -> bool {
    vector
        .to_array()
        .into_iter()
        .zip(snapshot)
        .all(|(left, right)| left.to_bits() == right.to_bits())
}

fn vec3_bits_equal(vector: glam::Vec3, snapshot: [f32; 3]) -> bool {
    vector
        .to_array()
        .into_iter()
        .zip(snapshot)
        .all(|(left, right)| left.to_bits() == right.to_bits())
}

fn f32_bits_equal(left: f32, right: f32) -> bool {
    left.to_bits() == right.to_bits()
}

fn rect_bits_equal(left: Rect, right: Rect) -> bool {
    f32_bits_equal(left.x, right.x)
        && f32_bits_equal(left.y, right.y)
        && f32_bits_equal(left.width, right.width)
        && f32_bits_equal(left.height, right.height)
}

fn optional_rect_bits_equal(left: Option<Rect>, right: Option<Rect>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => rect_bits_equal(left, right),
        (None, None) => true,
        _ => false,
    }
}

fn scroll_node_payload_equal(node: ScrollNode, snapshot: ScrollGeometrySnapshot) -> bool {
    node.configured_axis == snapshot.configured_axis
        && f32_bits_equal(node.offset.x, snapshot.offset[0])
        && f32_bits_equal(node.offset.y, snapshot.offset[1])
        && rect_bits_equal(node.viewport, snapshot.scrollport_rect)
        && f32_bits_equal(node.content_size.width, snapshot.content_size[0])
        && f32_bits_equal(node.content_size.height, snapshot.content_size[1])
        && rect_bits_equal(
            node.layout_content_bounds_at_zero,
            snapshot.layout_content_bounds_at_zero,
        )
        && scrollbar_overlay_bits_equal(node.scrollbar_overlay, snapshot.scrollbar_overlay)
}

fn scrollbar_overlay_bits_equal(
    left: ScrollbarOverlayWitness,
    right: ScrollbarOverlayWitness,
) -> bool {
    optional_rect_bits_equal(left.vertical_track, right.vertical_track)
        && optional_rect_bits_equal(left.vertical_thumb, right.vertical_thumb)
        && optional_rect_bits_equal(left.horizontal_track, right.horizontal_track)
        && optional_rect_bits_equal(left.horizontal_thumb, right.horizontal_thumb)
        && left.interaction == right.interaction
        && left.paint_state == right.paint_state
        && f32_bits_equal(left.sampled_alpha, right.sampled_alpha)
        && f32_bits_equal(left.shadow_blur_radius, right.shadow_blur_radius)
}

fn rect_is_finite_non_negative(rect: Rect) -> bool {
    rect.x.is_finite()
        && rect.y.is_finite()
        && rect.width.is_finite()
        && rect.height.is_finite()
        && rect.width >= 0.0
        && rect.height >= 0.0
        && (rect.x + rect.width).is_finite()
        && (rect.y + rect.height).is_finite()
}

fn rect_contains_rect(outer: Rect, inner: Rect) -> bool {
    rect_is_finite_non_negative(outer)
        && rect_is_finite_non_negative(inner)
        && inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

fn scroll_geometry_snapshot_is_valid(snapshot: ScrollGeometrySnapshot) -> bool {
    let viewport = snapshot.scrollport_rect;
    let bounds = snapshot.layout_content_bounds_at_zero;
    if !rect_is_finite_non_negative(viewport)
        || viewport.width <= 0.0
        || viewport.height <= 0.0
        || !rect_is_finite_non_negative(bounds)
        || snapshot.content_size.iter().any(|value| !value.is_finite())
        || snapshot.content_size[0] < viewport.width
        || snapshot.content_size[1] < viewport.height
        || !f32_bits_equal(bounds.x, viewport.x)
        || !f32_bits_equal(bounds.y, viewport.y)
        || !f32_bits_equal(bounds.width, snapshot.content_size[0])
        || !f32_bits_equal(bounds.height, snapshot.content_size[1])
        || snapshot
            .offset
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0)
    {
        return false;
    }

    let max_x = (snapshot.content_size[0] - viewport.width).max(0.0);
    let max_y = (snapshot.content_size[1] - viewport.height).max(0.0);
    if snapshot.offset[0] > max_x || snapshot.offset[1] > max_y {
        return false;
    }

    let overlay = snapshot.scrollbar_overlay;
    if !overlay.shadow_blur_radius.is_finite()
        || overlay.shadow_blur_radius < 0.0
        || !overlay.sampled_alpha.is_finite()
        || !(0.0..=1.0).contains(&overlay.sampled_alpha)
        || overlay.vertical_track.is_some() != overlay.vertical_thumb.is_some()
        || overlay.horizontal_track.is_some() != overlay.horizontal_thumb.is_some()
        || overlay
            .vertical_track
            .zip(overlay.vertical_thumb)
            .is_some_and(|(track, thumb)| !rect_contains_rect(track, thumb))
        || overlay
            .horizontal_track
            .zip(overlay.horizontal_thumb)
            .is_some_and(|(track, thumb)| !rect_contains_rect(track, thumb))
        || (overlay.vertical_track.is_some()
            && !matches!(
                snapshot.configured_axis,
                ScrollAxisSnapshot::Vertical | ScrollAxisSnapshot::Both
            ))
        || (overlay.horizontal_track.is_some()
            && !matches!(
                snapshot.configured_axis,
                ScrollAxisSnapshot::Horizontal | ScrollAxisSnapshot::Both
            ))
    {
        return false;
    }
    let has_geometry = overlay.vertical_track.is_some() || overlay.horizontal_track.is_some();
    if matches!(
        overlay.interaction.dragging_axis,
        Some(ScrollAxisSnapshot::Both)
    ) || (matches!(
        overlay.interaction.dragging_axis,
        Some(ScrollAxisSnapshot::Vertical)
    ) && overlay.vertical_track.is_none())
        || (matches!(
            overlay.interaction.dragging_axis,
            Some(ScrollAxisSnapshot::Horizontal)
        ) && overlay.horizontal_track.is_none())
    {
        return false;
    }
    let alpha_is_hidden = overlay.sampled_alpha.to_bits() == 0.0_f32.to_bits();
    let alpha_is_opaque = overlay.sampled_alpha.to_bits() == 1.0_f32.to_bits();
    let forced_opaque = overlay.interaction.hovered || overlay.interaction.dragging_axis.is_some();
    if (has_geometry && forced_opaque && !alpha_is_opaque)
        || (has_geometry
            && !forced_opaque
            && overlay.interaction.has_interaction_timestamp != !alpha_is_hidden)
    {
        return false;
    }
    let expected_paint_state = if !has_geometry {
        ScrollbarPaintStateWitness::NotPaintable
    } else if alpha_is_opaque {
        ScrollbarPaintStateWitness::OpaqueNow
    } else if alpha_is_hidden {
        ScrollbarPaintStateWitness::HiddenNow
    } else {
        ScrollbarPaintStateWitness::TranslucentNow
    };
    overlay.paint_state == expected_paint_state && (has_geometry || alpha_is_hidden)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod spatial_projection_tests;

impl LayoutPositionNodeSnapshot {
    pub(crate) fn has_valid_values(&self) -> bool {
        !(self.id.0 != self.owner
            || self.owner.is_null()
            || self.generation == 0
            || self
                .translation_at_scroll_zero
                .to_array()
                .into_iter()
                .chain(self.child_reference_offset_at_scroll_zero.to_array())
                .any(|value| !value.is_finite()))
    }
}

impl VisualOffsetNodeSnapshot {
    pub(crate) fn has_valid_values(&self) -> bool {
        !(self.id.0 != self.owner
            || self.owner.is_null()
            || self.generation == 0
            || self
                .offset
                .to_array()
                .into_iter()
                .any(|value| !value.is_finite()))
    }
}

impl ScrollNodeSnapshot {
    pub(crate) fn has_valid_values(&self) -> bool {
        !(self.id.0 != self.owner
            || self.owner.is_null()
            || self.generation == 0
            || self
                .offset
                .to_array()
                .into_iter()
                .any(|value| !value.is_finite()))
    }
}
