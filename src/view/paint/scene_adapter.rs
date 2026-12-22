//! Feeds the frame graph's scene from a recorded [`PaintArtifact`], until
//! components record into the scene themselves.
//!
//! Every chunk becomes one segment under the root, or two when its outer
//! shadows are clipped differently from the rest. Segments are matched with
//! the last frame's by chunk id and role. Content, groups and order are
//! compared separately, and only what differs changes the scene.

use std::collections::hash_map::Entry;
use std::ops::Range;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::localization::neutralize_artifact_surface_opacity;
use super::{
    ArtifactSurfaceLocalizationError, PaintArtifact, PaintChunk, PaintChunkFrame, PaintChunkId,
    PaintContentRevision, PaintOp, PaintOwnerSnapshot, PaintPayloadIdentity,
    shared_sequence::SharedSequence,
};
use crate::view::compositor::property_tree::ClipNodeId;
use crate::view::frame_graph::scene::delta::{SceneDelta, SceneError};
use crate::view::frame_graph::scene::groups::{GroupRefs, SegmentFrame, SnapNodeId};
use crate::view::frame_graph::scene::snap_chain::SnapNode;
use crate::view::frame_graph::scene::{Command, CommandId, OrderItem, Scene, SegmentId};
use crate::view::frame_graph::schedule::command::ContentVersion;
use crate::view::node_arena::NodeKey;
use outer_shadows::exact_self_clip_shadow_prefix_len;
use traits::command_traits;

#[cfg(test)]
pub(crate) mod artifact_properties;
pub(crate) mod draw;
mod outer_shadows;
pub(crate) mod traits;

#[derive(Default)]
pub(crate) struct SceneAdapter {
    scene: Scene<PaintOp>,
    segments: FxHashMap<SegmentKey, RecordedSegment>,
    last_content: ContentVersion,
    /// Those of the last artifact.
    owners: Vec<PaintOwnerSnapshot>,
    has_duplicate_owners: bool,
    /// Of the last artifact, if all of it is in the scene.
    chunks: Option<SharedSequence<PaintChunk>>,
    #[cfg(test)]
    pub(crate) compared_chunks: usize,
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
        self.sync_owners(artifact, &mut problems);
        let changed = self.chunks.take();
        match changed.and_then(|old| changed_sources(&old, artifact)) {
            Some(changed) => {
                for source in &changed {
                    let recorded = self.segments.get(&source.key());
                    let after =
                        recorded.and_then(|it| self.scene.previous(OrderItem::Segment(it.id)));
                    self.sync_source(artifact, source, after, &mut problems);
                }
            }
            None => self.sync_everything(artifact, &mut problems),
        }
        self.chunks = problems.is_empty().then(|| artifact.chunks.clone());
        SceneUpdate {
            deltas: self.scene.take_deltas(),
            problems,
        }
    }

    /// Makes the snap chain match the artifact's owners.
    fn sync_owners(&mut self, artifact: &PaintArtifact, problems: &mut Vec<AdapterProblem>) {
        let owners = &artifact.owner_nodes;
        fn ids(owners: &[PaintOwnerSnapshot]) -> impl Iterator<Item = NodeKey> {
            owners.iter().map(|it| it.owner)
        }
        if self.owners.len() == owners.len()
            && !self.has_duplicate_owners
            && ids(&self.owners).eq(ids(owners))
        {
            for (old, new) in self.owners.iter_mut().zip(owners) {
                if old != new {
                    let id = SnapNodeId(new.owner);
                    self.scene.set_snap_node(id, Some(snap_node(new)));
                    *old = *new;
                }
            }
            return;
        }
        let mut seen = FxHashSet::default();
        let mut duplicates = FxHashSet::default();
        for owner in ids(owners) {
            // More than two of the same owner are still one problem.
            if !seen.insert(owner) && duplicates.insert(owner) {
                problems.push(AdapterProblem::DuplicateOwner(owner));
            }
        }
        for owner in ids(&self.owners).filter(|owner| !seen.contains(owner)) {
            self.scene.set_snap_node(SnapNodeId(owner), None);
        }
        for new in owners {
            let node = (!duplicates.contains(&new.owner)).then(|| snap_node(new));
            self.scene.set_snap_node(SnapNodeId(new.owner), node);
        }
        self.has_duplicate_owners = !duplicates.is_empty();
        self.owners.clone_from(owners);
    }

    /// Compares every segment with the scene.
    fn sync_everything(&mut self, artifact: &PaintArtifact, problems: &mut Vec<AdapterProblem>) {
        let sources = segment_sources(artifact, problems);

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
            after = self
                .sync_source(artifact, source, after, problems)
                .or(after);
        }
    }

    /// Makes one segment match its source, right after `after`. Returns it
    /// unless it had to be left out.
    fn sync_source(
        &mut self,
        artifact: &PaintArtifact,
        source: &SegmentSource<'_>,
        after: Option<OrderItem>,
        problems: &mut Vec<AdapterProblem>,
    ) -> Option<OrderItem> {
        let chunk = source.chunk.id;
        #[cfg(test)]
        {
            self.compared_chunks += 1;
        }
        match self.sync_segment(artifact, source, after) {
            Ok(recorded) => {
                let malformed = recorded.malformed.iter();
                problems.extend(malformed.map(|&(index, error)| AdapterProblem::Command {
                    chunk,
                    index,
                    error,
                }));
                Some(OrderItem::Segment(recorded.id))
            }
            Err(error) => {
                problems.push(AdapterProblem::Scene { chunk, error });
                // Starts over in the next frame.
                if let Some(recorded) = self.segments.remove(&source.key()) {
                    let _ = self.scene.remove_segment(recorded.id);
                }
                None
            }
        }
    }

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
                    // What was recorded can differ in just the opacity.
                    if let Some(id) = *command
                        && scene
                            .command(id)
                            .is_some_and(|old| old.traits == traits && old.params == params)
                    {
                        after = Some(OrderItem::Command(id));
                        continue;
                    }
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
        let Some(mut source) = whole_chunk(artifact, chunk) else {
            problems.push(AdapterProblem::CommandRange(chunk.id));
            continue;
        };
        if !seen.insert(chunk.id) {
            problems.push(AdapterProblem::DuplicateChunk(chunk.id));
            continue;
        }
        if let Some(shadows) = exact_self_clip_shadow_prefix_len(artifact, chunk) {
            sources.push(SegmentSource {
                chunk,
                role: SegmentRole::OuterShadow,
                ops: 0..shadows,
                groups: GroupRefs {
                    clip: clip_above(artifact, chunk),
                    ..source.groups
                },
            });
            source.ops.start = shadows;
        }
        sources.push(source);
    }
    sources
}

/// All of a chunk as one segment. `None` if its commands are not there.
fn whole_chunk<'a>(artifact: &PaintArtifact, chunk: &'a PaintChunk) -> Option<SegmentSource<'a>> {
    let range = &chunk.op_range;
    if range.start > range.end || range.end > artifact.ops.len() {
        return None;
    }
    let frame = match chunk.frame {
        PaintChunkFrame::Layout => SegmentFrame::Layout,
        PaintChunkFrame::Viewport => SegmentFrame::Viewport,
    };
    let snap = Some(SnapNodeId(chunk.owner));
    Some(SegmentSource {
        chunk,
        role: SegmentRole::Rest,
        ops: 0..range.len(),
        groups: GroupRefs::new(chunk.properties, frame, snap),
    })
}

/// The chunks that may differ from `old`: those not in the same block of
/// memory. `None` if changing their segments is not all there is to do.
fn changed_sources<'a>(
    old: &SharedSequence<PaintChunk>,
    artifact: &'a PaintArtifact,
) -> Option<Vec<SegmentSource<'a>>> {
    let new = &artifact.chunks;
    // A chunk of its own can come to two segments.
    if old.len() != new.len() || new.len() < 2 {
        return None;
    }
    let mut changed = Vec::new();
    let mut index = 0;
    while index < new.len() {
        if let (Some(old), Some(new)) = (old.shared_block_at(index), new.shared_block_at(index))
            && old.0 == new.0
            && Arc::ptr_eq(old.1, new.1)
        {
            let mut ends = new.1.iter().map(|chunk| chunk.op_range.end);
            if ends.any(|end| end > artifact.ops.len()) {
                return None;
            }
            index = new.0 + new.1.len();
            continue;
        }
        let chunk = new.get(index)?;
        if old.get(index)?.id != chunk.id {
            return None;
        }
        changed.push(whole_chunk(artifact, chunk)?);
        index += 1;
    }
    Some(changed)
}

/// The clip the chunk's own clip hangs from.
fn clip_above(artifact: &PaintArtifact, chunk: &PaintChunk) -> Option<ClipNodeId> {
    let mut clips = artifact.clip_nodes.iter();
    clips
        .find(|clip| Some(clip.id) == chunk.properties.clip)?
        .parent
}

fn snap_node(snapshot: &PaintOwnerSnapshot) -> SnapNode {
    let snap = &snapshot.snap;
    SnapNode {
        parent: snapshot.parent.map(SnapNodeId),
        frame: snap.frame,
        points: snap
            .points_bits
            .map(|point| point.map(|bits| bits.map(f32::from_bits))),
    }
}
