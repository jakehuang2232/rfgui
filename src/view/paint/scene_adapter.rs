//! Feeds the frame graph's scene from a recorded [`PaintArtifact`], until
//! components record into the scene themselves.
//!
//! Every chunk becomes one segment under the root, or two when its outer
//! shadows are clipped differently from the rest. Segments are matched with
//! the last frame's by chunk id and role. Content, groups and order are
//! compared separately, and only what differs changes the scene.

use std::collections::hash_map::Entry;
use std::ops::Range;

use rustc_hash::{FxHashMap, FxHashSet};

use super::compiler::{exact_self_clip_shadow_prefix_len, neutralize_artifact_surface_opacity};
use super::{
    ArtifactSurfaceLocalizationError, PaintArtifact, PaintChunk, PaintChunkFrame, PaintChunkId,
    PaintContentRevision, PaintOp, PaintPayloadIdentity, RETAINED_CHILD_MASK_SLOT,
};
use crate::view::compositor::property_tree::ClipNodeId;
use crate::view::frame_graph::scene::delta::{SceneDelta, SceneError};
use crate::view::frame_graph::scene::groups::{GroupRefs, SegmentFrame, SnapNodeId};
use crate::view::frame_graph::scene::snap_chain::{SnapChain, SnapNode};
use crate::view::frame_graph::scene::{
    Command, CommandId, CommandTraits, OrderItem, Scene, SegmentId,
};
use crate::view::frame_graph::schedule::command::{ContentVersion, EffectSet, Permits};
use crate::view::node_arena::NodeKey;

#[cfg(test)]
pub(crate) mod artifact_properties;

#[derive(Default)]
pub(crate) struct SceneAdapter {
    scene: Scene<PaintOp>,
    segments: FxHashMap<SegmentKey, RecordedSegment>,
    last_content: ContentVersion,
}

/// What one update did.
#[derive(Debug, Default)]
pub(crate) struct SceneUpdate {
    pub deltas: Vec<SceneDelta>,
    /// Everything of the artifact the scene is missing, whether or not it was
    /// already missing in the last frame.
    pub problems: Vec<AdapterProblem>,
}

/// Something left out of the scene. The rest of the artifact is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdapterProblem {
    /// The chunk names commands the artifact does not have.
    CommandRange(PaintChunkId),
    /// An earlier chunk has the same id. This one is left out.
    DuplicateChunk(PaintChunkId),
    /// The chunk's command at `index` is malformed.
    Command {
        chunk: PaintChunkId,
        index: usize,
        error: ArtifactSurfaceLocalizationError,
    },
    /// The artifact describes the owner more than once. It is left out of the
    /// snap chain, so segments that need it do not resolve.
    DuplicateOwner(NodeKey),
    /// The scene refused a change to this chunk's segment.
    Scene {
        chunk: PaintChunkId,
        error: SceneError,
    },
}

/// The part of a chunk a segment holds. Not an index, so that the rest keeps
/// its segment when shadows come and go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SegmentRole {
    OuterShadow,
    Rest,
}

type SegmentKey = (PaintChunkId, SegmentRole);

/// A segment as the artifact describes it.
struct SegmentSource<'a> {
    chunk: &'a PaintChunk,
    role: SegmentRole,
    /// Within the chunk.
    ops: Range<usize>,
    groups: GroupRefs,
}

struct RecordedSegment {
    id: SegmentId,
    content: SegmentContent,
    /// By index within the segment; `None` for a malformed command.
    commands: Vec<Option<CommandId>>,
    /// Malformed commands, by index within the chunk.
    malformed: Vec<(usize, ArtifactSurfaceLocalizationError)>,
}

/// What a segment's commands were made from. Equal content means equal
/// commands; the opposite does not hold.
struct SegmentContent {
    payload_identity: PaintPayloadIdentity,
    revision: PaintContentRevision,
    bounds_bits: [u32; 4],
    frame: PaintChunkFrame,
    ops: Range<usize>,
}

impl SceneAdapter {
    pub(crate) fn scene(&self) -> &Scene<PaintOp> {
        &self.scene
    }

    /// Makes the scene match `artifact`.
    pub(crate) fn update(&mut self, artifact: &PaintArtifact) -> SceneUpdate {
        let mut problems = Vec::new();
        self.scene
            .set_snap_chain(snap_chain(artifact, &mut problems));
        let sources = segment_sources(artifact, &mut problems);

        // Everything gone leaves first, so that what is left keeps its
        // neighbours and does not look moved.
        let kept: FxHashSet<_> = sources.iter().map(SegmentSource::key).collect();
        let scene = &mut self.scene;
        self.segments.retain(|key, recorded| {
            if kept.contains(key) {
                return true;
            }
            if let Err(error) = scene.remove_segment(recorded.id) {
                problems.push(AdapterProblem::Scene {
                    chunk: key.0,
                    error,
                });
            }
            false
        });

        let mut after = None;
        for source in &sources {
            let chunk = source.chunk.id;
            match self.sync_segment(artifact, source, after) {
                Ok(recorded) => {
                    let malformed = recorded.malformed.iter();
                    problems.extend(malformed.map(|&(index, error)| AdapterProblem::Command {
                        chunk,
                        index,
                        error,
                    }));
                    after = Some(OrderItem::Segment(recorded.id));
                }
                Err(error) => {
                    problems.push(AdapterProblem::Scene { chunk, error });
                    // Starts over in the next frame.
                    if let Some(recorded) = self.segments.remove(&source.key()) {
                        let _ = self.scene.remove_segment(recorded.id);
                    }
                }
            }
        }
        SceneUpdate {
            deltas: self.scene.take_deltas(),
            problems,
        }
    }

    /// Makes one segment match its source, right after `after`.
    fn sync_segment(
        &mut self,
        artifact: &PaintArtifact,
        source: &SegmentSource<'_>,
        after: Option<OrderItem>,
    ) -> Result<&RecordedSegment, SceneError> {
        let scene = &mut self.scene;
        let recorded = match self.segments.entry(source.key()) {
            Entry::Occupied(entry) => {
                let recorded = entry.into_mut();
                let item = OrderItem::Segment(recorded.id);
                if scene.previous(item) != after {
                    scene.move_item(item, scene.root(), after)?;
                }
                if scene.groups(recorded.id) != Some(source.groups) {
                    scene.regroup(recorded.id, source.groups)?;
                }
                if recorded.content.is_of(source) {
                    return Ok(recorded);
                }
                recorded.content = SegmentContent::new(source);
                recorded
            }
            Entry::Vacant(entry) => entry.insert(RecordedSegment {
                id: scene.insert_segment(scene.root(), after, source.groups)?,
                content: SegmentContent::new(source),
                commands: Vec::new(),
                malformed: Vec::new(),
            }),
        };
        recorded.sync_commands(scene, artifact, source, &mut self.last_content)?;
        Ok(recorded)
    }
}

impl RecordedSegment {
    /// Replaces the content of every command, matching them by index.
    fn sync_commands(
        &mut self,
        scene: &mut Scene<PaintOp>,
        artifact: &PaintArtifact,
        source: &SegmentSource<'_>,
        last_content: &mut ContentVersion,
    ) -> Result<(), SceneError> {
        for id in self
            .commands
            .drain(source.ops.len().min(self.commands.len())..)
        {
            if let Some(id) = id {
                scene.remove_command(id)?;
            }
        }
        self.commands.resize(source.ops.len(), None);
        self.malformed.clear();

        let mut after = None;
        for (command, index) in self.commands.iter_mut().zip(source.ops.clone()) {
            let Some(op) = artifact.ops.get(source.chunk.op_range.start + index) else {
                continue;
            };
            let traits = command_traits(source.chunk, op);
            // Opacity comes from the segment's effect, not from the command.
            match neutralize_artifact_surface_opacity(op.clone()) {
                Ok(params) => {
                    last_content.0 += 1;
                    let new = Command {
                        traits,
                        content: *last_content,
                        params,
                    };
                    let id = match *command {
                        Some(id) => {
                            scene.update_content(id, new)?;
                            id
                        }
                        None => scene.insert_command(self.id, after, new)?,
                    };
                    *command = Some(id);
                    after = Some(OrderItem::Command(id));
                }
                Err(error) => {
                    if let Some(id) = command.take() {
                        scene.remove_command(id)?;
                    }
                    self.malformed.push((index, error));
                }
            }
        }
        Ok(())
    }
}

impl SegmentSource<'_> {
    fn key(&self) -> SegmentKey {
        (self.chunk.id, self.role)
    }
}

impl SegmentContent {
    fn new(source: &SegmentSource<'_>) -> Self {
        let chunk = source.chunk;
        Self {
            payload_identity: chunk.payload_identity.clone(),
            revision: chunk.content_revision,
            bounds_bits: bounds_bits(chunk),
            frame: chunk.frame,
            ops: source.ops.clone(),
        }
    }

    fn is_of(&self, source: &SegmentSource<'_>) -> bool {
        let chunk = source.chunk;
        self.ops == source.ops
            && self.revision == chunk.content_revision
            && self.frame == chunk.frame
            && self.bounds_bits == bounds_bits(chunk)
            && self.payload_identity == chunk.payload_identity
    }
}

fn bounds_bits(chunk: &PaintChunk) -> [u32; 4] {
    let bounds = chunk.bounds;
    [bounds.x, bounds.y, bounds.width, bounds.height].map(f32::to_bits)
}

/// Every segment the scene should have, in paint order.
fn segment_sources<'a>(
    artifact: &'a PaintArtifact,
    problems: &mut Vec<AdapterProblem>,
) -> Vec<SegmentSource<'a>> {
    let mut sources = Vec::with_capacity(artifact.chunks.len());
    let mut seen = FxHashSet::default();
    for chunk in artifact.chunks.iter() {
        let range = &chunk.op_range;
        if range.start > range.end || range.end > artifact.ops.len() {
            problems.push(AdapterProblem::CommandRange(chunk.id));
            continue;
        }
        if !seen.insert(chunk.id) {
            problems.push(AdapterProblem::DuplicateChunk(chunk.id));
            continue;
        }
        let frame = match chunk.frame {
            PaintChunkFrame::Layout => SegmentFrame::Layout,
            PaintChunkFrame::Viewport => SegmentFrame::Viewport,
        };
        let snap = Some(SnapNodeId(chunk.owner));
        let groups = GroupRefs::new(chunk.properties, frame, snap);
        let shadows = exact_self_clip_shadow_prefix_len(artifact, chunk);
        if let Some(shadows) = shadows {
            sources.push(SegmentSource {
                chunk,
                role: SegmentRole::OuterShadow,
                ops: 0..shadows,
                groups: GroupRefs {
                    clip: clip_above(artifact, chunk),
                    ..groups
                },
            });
        }
        sources.push(SegmentSource {
            chunk,
            role: SegmentRole::Rest,
            ops: shadows.unwrap_or(0)..range.len(),
            groups,
        });
    }
    sources
}

/// The clip the chunk's own clip hangs from.
fn clip_above(artifact: &PaintArtifact, chunk: &PaintChunk) -> Option<ClipNodeId> {
    let mut clips = artifact.clip_nodes.iter();
    clips
        .find(|clip| Some(clip.id) == chunk.properties.clip)?
        .parent
}

fn snap_chain(artifact: &PaintArtifact, problems: &mut Vec<AdapterProblem>) -> SnapChain {
    let mut chain = SnapChain::default();
    let mut duplicates = Vec::new();
    for snapshot in &artifact.owner_nodes {
        let node = SnapNode {
            parent: snapshot.parent.map(SnapNodeId),
            frame: snapshot.snap.frame,
            points: snapshot
                .snap
                .points_bits
                .map(|point| point.map(|bits| bits.map(f32::from_bits))),
        };
        if chain.insert(SnapNodeId(snapshot.owner), node).is_some() {
            duplicates.push(snapshot.owner);
        }
    }
    for owner in duplicates {
        // More than two of the same owner are still one problem.
        if chain.remove(SnapNodeId(owner)).is_some() {
            problems.push(AdapterProblem::DuplicateOwner(owner));
        }
    }
    chain
}

fn command_traits(chunk: &PaintChunk, op: &PaintOp) -> CommandTraits {
    let is_mask = chunk.id.slot == RETAINED_CHILD_MASK_SLOT;
    let mut permits = Permits::CULL | Permits::MERGE | Permits::ORDER_BY_RESOURCES;
    if is_mask {
        // One command raises the stencil and a later one lowers it again.
        // Skipping only one of them would clip everything after it.
        permits -= Permits::CULL;
    }
    let bounds = chunk.bounds;
    CommandTraits {
        bounds: Some(crate::ui::Rect::new(
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
        )),
        permits,
        absorbs: absorbed_effects(op, is_mask),
        retargetable: true,
    }
}

/// The group effects one command can apply by itself.
fn absorbed_effects(op: &PaintOp, is_mask: bool) -> EffectSet {
    let moved_and_clipped = EffectSet::TRANSLATE | EffectSet::RECT_CLIP;
    let textured =
        moved_and_clipped | EffectSet::AFFINE | EffectSet::PROJECTIVE | EffectSet::OPACITY;
    // A clip inside the command does not move with it.
    let unless_clipped = |clipped: bool, effects| {
        if clipped { EffectSet::empty() } else { effects }
    };
    match op {
        // A mask writes no color for an opacity to change.
        PaintOp::DrawRect(_) if is_mask => moved_and_clipped,
        PaintOp::DrawRect(_) | PaintOp::PreparedShadow(_) => moved_and_clipped | EffectSet::OPACITY,
        // The border is drawn over the edge of the fill.
        PaintOp::PreparedInlineIfcDecoration(op) if op.border.is_some() => moved_and_clipped,
        PaintOp::PreparedInlineIfcDecoration(_) => moved_and_clipped | EffectSet::OPACITY,
        // The thumb lies on the track, and each lies on its own shadow.
        PaintOp::PreparedScrollbarOverlay(_) => moved_and_clipped,
        // Glyphs can overlap.
        PaintOp::PreparedText(op) => unless_clipped(
            op.params.scissor_rect.is_some() || op.params.stencil_clip_id.is_some(),
            moved_and_clipped,
        ),
        PaintOp::PreparedImage(op) => unless_clipped(op.params.scissor_rect.is_some(), textured),
        PaintOp::PreparedSvg(op) => unless_clipped(op.params.scissor_rect.is_some(), textured),
        PaintOp::PreparedGpu(op) => unless_clipped(op.params.scissor_rect.is_some(), textured),
    }
}
