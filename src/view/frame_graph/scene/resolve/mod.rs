//! Stage 1: where every segment lands and what its groups amount to.
//!
//! A [`Resolver`] answers for one frame. It derives a node's value when it is
//! first asked for, from its parent's, and remembers it, including when there
//! is none. An error therefore reaches exactly what depends on the broken
//! node, and names that node.
//!
//! f32 addition does not associate, so the order of every sum here is part of
//! the result.

mod chain;
pub(crate) mod clip;
pub(crate) mod error;
mod positions;
pub(crate) mod properties;
pub(crate) mod transform;

use glam::Vec2;
use rustc_hash::{FxHashMap, FxHashSet};

use super::bounds::{Bounds, moved};
use super::groups::{GroupId, GroupRefs, SegmentFrame};
use crate::view::base_component::paint_offset_after_owner_snap;
#[cfg(test)]
use crate::view::compositor::property_tree::LayoutPositionNodeId;
use crate::view::compositor::property_tree::{
    ClipBehavior, ClipNodeId, ClipNodeRole, EffectNodeId, ScrollNodeId, SnapNodeId, TransformNodeId,
};
use crate::view::node_arena::NodeKey;
use chain::ChainMemo;
use clip::{FoldedClip, PlacedClip};
use error::{ResolveError, Resolved};
use positions::Positions;
use properties::PropertySource;
use transform::ResolvedTransform;

pub(crate) struct Resolver<'a, P> {
    properties: &'a P,
    scale_factor: f32,
    positions: Positions<'a, P>,
    scroll_displacements: FxHashMap<ScrollNodeId, Resolved<Vec2>>,
    /// Of the chains that start from no offset.
    snap_offsets: ChainMemo<SnapNodeId, [f32; 2]>,
    /// Of the others, by the bits of the offset they start from.
    host_snap_offsets: FxHashMap<[u32; 2], ChainMemo<SnapNodeId, [f32; 2]>>,
    placed_clips: FxHashMap<ClipNodeId, Resolved<PlacedClip>>,
    /// By the clip each chain stops below.
    folded_clips: FxHashMap<Option<ClipNodeId>, ChainMemo<ClipNodeId, FoldedClip>>,
    root_replaces: ChainMemo<ClipNodeId, Option<ClipNodeId>>,
    nearest_replaces: ChainMemo<ClipNodeId, Option<ClipNodeId>>,
    transforms: FxHashMap<TransformNodeId, Resolved<ResolvedTransform>>,
}

/// The two translations that carry a segment's coordinates into the viewport.
/// They are applied one after the other, never summed first. `None` is a
/// step that is not taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SegmentPlacement {
    /// The layout frame's origin, or how far the scrolls above moved it.
    pub origin: Option<[f32; 2]>,
    /// The owner's pixel snap.
    pub snap: Option<[f32; 2]>,
}

impl SegmentPlacement {
    /// `bounds` in the viewport. `None` when that is not finite.
    pub(crate) fn apply(self, bounds: Bounds) -> Option<Bounds> {
        let mut steps = [self.origin, self.snap].into_iter().flatten();
        // Moved by nothing as well, so that it is checked either way.
        moved(steps.try_fold(bounds, moved)?, [0.0; 2])
    }
}

impl<'a, P: PropertySource> Resolver<'a, P> {
    /// `scale_factor` is the device's, whatever a segment is drawn into.
    pub(crate) fn new(properties: &'a P, scale_factor: f32) -> Self {
        Self {
            properties,
            scale_factor,
            positions: Positions::new(properties),
            scroll_displacements: FxHashMap::default(),
            snap_offsets: ChainMemo::default(),
            host_snap_offsets: FxHashMap::default(),
            placed_clips: FxHashMap::default(),
            folded_clips: FxHashMap::default(),
            root_replaces: ChainMemo::default(),
            nearest_replaces: ChainMemo::default(),
            transforms: FxHashMap::default(),
        }
    }

    /// Makes room for the values of about `count` more owners.
    pub(crate) fn reserve(&mut self, count: usize) {
        self.positions.reserve(count);
        self.snap_offsets.reserve(count);
    }

    pub(crate) fn properties(&self) -> &'a P {
        self.properties
    }

    /// The owner's position without any visual offset of its own.
    #[cfg(test)]
    pub(crate) fn layout_position(&mut self, id: LayoutPositionNodeId) -> Resolved<Vec2> {
        self.positions.layout_position(id)
    }

    /// Where the origin of the owner's layout frame lands.
    #[cfg(test)]
    pub(crate) fn frame_origin(&mut self, owner: NodeKey) -> Resolved<Vec2> {
        self.positions.frame_origin(owner)
    }

    /// How far a scroll and the ones above it move their contents.
    ///
    /// The sum starts at `id` and goes up, so a parent's sum is no use for a
    /// child's: each scroll node walks its whole chain once.
    pub(crate) fn scroll_displacement(&mut self, id: ScrollNodeId) -> Resolved<Vec2> {
        if let Some(resolved) = self.scroll_displacements.get(&id) {
            return *resolved;
        }
        let resolved = self.sum_scrolls(id);
        self.scroll_displacements.insert(id, resolved);
        resolved
    }

    fn sum_scrolls(&self, id: ScrollNodeId) -> Resolved<Vec2> {
        let mut displacement = Vec2::ZERO;
        let mut seen = FxHashSet::default();
        let mut cursor = Some(id);
        while let Some(id) = cursor {
            if !seen.insert(id) {
                return Err(ResolveError::Cyclic(id.into()));
            }
            let node = properties::scroll(self.properties, id)?;
            displacement += node.offset;
            cursor = node.parent;
        }
        if displacement.is_finite() {
            Ok(displacement)
        } else {
            Err(ResolveError::Invalid(id.into()))
        }
    }

    /// The paint offset at a node of the snap chain, when the offset above
    /// the chain is `start`.
    pub(crate) fn snap_offset(
        &mut self,
        snap: Option<SnapNodeId>,
        start: [f32; 2],
    ) -> Resolved<[f32; 2]> {
        let Some(snap) = snap else {
            return Ok(start);
        };
        let (properties, scale_factor) = (self.properties, self.scale_factor);
        let positions = &mut self.positions;
        let memo = match start.map(f32::to_bits) {
            [0, 0] => &mut self.snap_offsets,
            start => self.host_snap_offsets.entry(start).or_default(),
        };
        memo.resolve(
            snap,
            start,
            |id| {
                let node = properties::snap(properties, id)?;
                Ok((node, node.parent))
            },
            |mut offset, id, node| {
                let origin = match node.frame {
                    Some(frame) if node.points != [None, None] => {
                        positions.frame_origin(frame.0)?
                    }
                    _ => Vec2::ZERO,
                };
                for [x, y] in node.points.into_iter().flatten() {
                    let point = [origin.x + x, origin.y + y];
                    offset = paint_offset_after_owner_snap(point, offset, scale_factor)
                        .ok_or(ResolveError::Invalid(id.into()))?;
                }
                Ok(offset)
            },
        )
    }

    /// What painting the whole viewport at `host_offset` adds to a placement.
    /// Only the change of the snapped offset counts, so nothing snaps twice.
    pub(crate) fn host_delta(
        &mut self,
        snap: Option<SnapNodeId>,
        host_offset: [f32; 2],
    ) -> Resolved<[f32; 2]> {
        if !host_offset.iter().all(|value| value.is_finite()) {
            return Err(ResolveError::InvalidHostOffset(snap));
        }
        let zero = self.snap_offset(snap, [0.0, 0.0])?;
        let host = if host_offset.map(f32::to_bits) == [0; 2] {
            zero
        } else {
            self.snap_offset(snap, host_offset)?
        };
        let delta = [host[0] - zero[0], host[1] - zero[1]];
        if delta.iter().all(|value| value.is_finite()) {
            Ok(delta)
        } else {
            Err(ResolveError::InvalidHostOffset(snap))
        }
    }

    pub(crate) fn placement(&mut self, groups: &GroupRefs) -> Resolved<SegmentPlacement> {
        let origin = match (groups.frame, groups.layout_position, groups.scroll) {
            (SegmentFrame::Layout, Some(frame), _) => {
                Some(self.positions.frame_origin(frame.0)?.to_array())
            }
            (SegmentFrame::Layout, None, _) => {
                return Err(ResolveError::MissingFrame(groups.snap));
            }
            (SegmentFrame::Viewport, _, Some(scroll)) => {
                let displacement = self.scroll_displacement(scroll)?;
                (displacement != Vec2::ZERO).then(|| (-displacement).to_array())
            }
            (SegmentFrame::Viewport, _, None) => None,
        };
        let snap = self.snap_offset(groups.snap, [0.0, 0.0])?;
        // Negative zero is a step: adding it can change a sign bit.
        let snaps = snap.map(f32::to_bits) != [0.0_f32.to_bits(); 2];
        Ok(SegmentPlacement {
            origin,
            snap: snaps.then_some(snap),
        })
    }

    /// One clip in the viewport, regardless of the clips above it.
    #[cfg(test)]
    pub(crate) fn placed_clip(&mut self, id: ClipNodeId) -> Resolved<PlacedClip> {
        clip::place(&mut self.placed_clips, &mut self.positions, id)
    }

    /// What the whole clip chain of a segment leaves visible.
    pub(crate) fn folded_clip(&mut self, leaf: Option<ClipNodeId>) -> Resolved<FoldedClip> {
        self.folded_clip_below(leaf, None)
    }

    /// The same for the part of the chain strictly below `boundary`, or for
    /// all of it when it does not pass through `boundary`.
    pub(crate) fn folded_clip_below(
        &mut self,
        leaf: Option<ClipNodeId>,
        boundary: Option<ClipNodeId>,
    ) -> Resolved<FoldedClip> {
        let Some(leaf) = leaf.filter(|_| leaf != boundary) else {
            return Ok(FoldedClip::UNCLIPPED);
        };
        let (properties, positions) = (self.properties, &mut self.positions);
        let placed = &mut self.placed_clips;
        self.folded_clips.entry(boundary).or_default().resolve(
            leaf,
            FoldedClip::UNCLIPPED,
            |id| {
                let above = clip::above(properties, id)?;
                Ok(((), above.filter(|_| above != boundary)))
            },
            |above, id, ()| Ok(above.clipped_by(clip::place(placed, positions, id)?)),
        )
    }

    /// The clip a chain hangs from, when it replaces everything above it:
    /// that of an element painted late, fixed to the viewport. Nothing any of
    /// its ancestors is clipped by applies to it. A clip that replaces but
    /// has a parent, or moves with its owner, belongs where it is.
    pub(crate) fn root_replace(
        &mut self,
        leaf: Option<ClipNodeId>,
    ) -> Resolved<Option<ClipNodeId>> {
        let (Some(leaf), properties) = (leaf, self.properties) else {
            return Ok(None);
        };
        self.root_replaces.resolve(
            leaf,
            None,
            |id| {
                let node = properties::clip(properties, id)?;
                Ok((node, node.parent))
            },
            |root, id, node| {
                let replaces =
                    node.behavior == ClipBehavior::Replace && !node.geometry.is_owner_local();
                Ok(match node.parent {
                    Some(_) => root,
                    None => replaces.then_some(id),
                })
            },
        )
    }

    /// The first clip on the way up that replaces everything above it. No
    /// clip above that one applies.
    pub(crate) fn nearest_replace(
        &mut self,
        leaf: Option<ClipNodeId>,
    ) -> Resolved<Option<ClipNodeId>> {
        let (Some(leaf), properties) = (leaf, self.properties) else {
            return Ok(None);
        };
        self.nearest_replaces.resolve(
            leaf,
            None,
            |id| {
                let node = properties::clip(properties, id)?;
                Ok((node.behavior, clip::above(properties, id)?))
            },
            |nearest, id, behavior| {
                Ok(match behavior {
                    ClipBehavior::Replace => Some(id),
                    ClipBehavior::Intersect => nearest,
                })
            },
        )
    }

    /// When the owner's own clip replaces those around it: the innermost
    /// owner around it whose child mask still applies.
    pub(crate) fn replaced_mask_scope(&self, owner: NodeKey) -> Option<Option<NodeKey>> {
        let role = ClipNodeRole::SelfClip;
        let clip = self.properties.clip(ClipNodeId { owner, role })?;
        (clip.behavior == ClipBehavior::Replace).then_some(clip.mask_scope)
    }

    /// The clip the owner of `group` itself paints under.
    pub(crate) fn paint_clip(&self, group: GroupId) -> Resolved<Option<ClipNodeId>> {
        let clip = self.properties.paint_clip(group.owner());
        clip.ok_or(ResolveError::Missing(group))
    }

    pub(crate) fn clips_contents(&self, owner: NodeKey) -> bool {
        let role = ClipNodeRole::ContentsClip;
        self.properties.clip(ClipNodeId { owner, role }).is_some()
    }

    /// The transform's own matrix. Those above it are not multiplied in.
    pub(crate) fn transform(&mut self, id: TransformNodeId) -> Resolved<ResolvedTransform> {
        if let Some(resolved) = self.transforms.get(&id) {
            return *resolved;
        }
        let resolved = transform::resolve(self.properties, &mut self.positions, id);
        self.transforms.insert(id, resolved);
        resolved
    }

    pub(crate) fn transform_above(&self, id: TransformNodeId) -> Resolved<Option<TransformNodeId>> {
        Ok(properties::transform(self.properties, id)?.parent)
    }

    pub(crate) fn effect_above(&self, id: EffectNodeId) -> Resolved<Option<EffectNodeId>> {
        Ok(properties::effect(self.properties, id)?.parent)
    }

    /// The effect's own opacity. Those above it are not multiplied in.
    pub(crate) fn opacity(&self, id: EffectNodeId) -> Resolved<f32> {
        Ok(properties::effect(self.properties, id)?.opacity)
    }
}
