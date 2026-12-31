//! Recordings read back from the scene, for tests that look at them or change
//! them by hand.

use std::ops::Range;

use rustc_hash::{FxHashMap, FxHashSet};

use super::segments::groups_of;
use super::traits::command_traits;
use super::{RecordedNode, RecordingStats, SceneRecorder};
use crate::view::base_component::Rect;
use crate::view::compositor::property_tree::{
    ClipNodeId, ClipNodeRole, ClipNodeSnapshot, EffectNodeId, EffectNodeSnapshot,
    LayoutPositionNodeId, LayoutPositionNodeSnapshot, PropertyTreeState, ScrollNodeId,
    ScrollNodeSnapshot, SnapNode, SnapNodeId, TransformNodeId, TransformNodeSnapshot,
    VisualOffsetNodeId, VisualOffsetNodeSnapshot,
};
use crate::view::compositor::{PaintGenerationTracker, PropertyTrees};
use crate::view::frame_graph::scene::OrderItem;
use crate::view::frame_graph::scene::child_clips::ChildClip;
use crate::view::frame_graph::scene::groups::GroupRefs;
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::paint::{
    PaintChunkFrame, PaintChunkId, PaintChunkMetadata, PaintContentRevision, PaintOp,
    PaintPayloadIdentity, RecordedChunk,
};

/// What a frame draws, with the property nodes to draw it with.
#[derive(Clone, Debug, Default)]
pub(crate) struct RecordedFrame {
    pub(crate) chunks: Vec<PaintChunk>,
    pub(crate) ops: Vec<PaintOp>,
    /// Every chunk's owner and the owner's ancestors, parents first.
    pub(crate) owner_nodes: Vec<PaintOwnerSnapshot>,
    pub(crate) clip_nodes: Vec<ClipNodeSnapshot>,
    pub(crate) effect_nodes: Vec<EffectNodeSnapshot>,
    pub(crate) transform_nodes: Vec<TransformNodeSnapshot>,
    pub(crate) layout_position_nodes: Vec<LayoutPositionNodeSnapshot>,
    pub(crate) visual_offset_nodes: Vec<VisualOffsetNodeSnapshot>,
    pub(crate) scroll_nodes: Vec<ScrollNodeSnapshot>,
    /// What does not follow from the owners alone.
    pub(crate) snap_nodes: Vec<(NodeKey, SnapNode)>,
    pub(crate) owner_property_states: Vec<OwnerPropertyState>,
}

/// A [`PaintChunkMetadata`] with the commands it is about.
#[derive(Clone, Debug)]
pub(crate) struct PaintChunk {
    pub(crate) id: PaintChunkId,
    pub(crate) owner: NodeKey,
    pub(crate) op_range: Range<usize>,
    pub(crate) frame: PaintChunkFrame,
    pub(crate) bounds: Rect,
    pub(crate) properties: PropertyTreeState,
    pub(crate) content_revision: PaintContentRevision,
    pub(crate) payload_identity: PaintPayloadIdentity,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PaintOwnerSnapshot {
    pub(crate) owner: NodeKey,
    pub(crate) parent: Option<NodeKey>,
    pub(crate) child_clip: Option<ChildClip>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OwnerPropertyState {
    pub(crate) owner: NodeKey,
    pub(crate) paint: PropertyTreeState,
    pub(crate) descendants: PropertyTreeState,
}

/// Records a frame from scratch.
pub(crate) fn record_surface_dag_frame_artifact(
    arena: &NodeArena,
    roots: &[NodeKey],
    property_trees: &PropertyTrees,
    paint_generations: &PaintGenerationTracker,
) -> RecordedFrame {
    record_surface_dag_frame_artifact_cached(
        arena,
        roots,
        property_trees,
        paint_generations,
        &mut SceneRecorder::default(),
    )
}

/// Records a frame on from what `recorder` has.
pub(crate) fn record_surface_dag_frame_artifact_cached(
    arena: &NodeArena,
    roots: &[NodeKey],
    property_trees: &PropertyTrees,
    paint_generations: &PaintGenerationTracker,
    recorder: &mut SceneRecorder,
) -> RecordedFrame {
    let mut left_out = FxHashSet::default();
    recorder.record(
        arena,
        roots,
        property_trees,
        paint_generations,
        &mut left_out,
    );
    recorder.recorded_frame(arena, property_trees)
}

/// Records a frame twice, walking every node both times. No host is asked for
/// its commands again, so its metadata alone tells what they are.
pub(crate) fn record_with_checked_metadata(
    arena: &NodeArena,
    roots: &[NodeKey],
    property_trees: &PropertyTrees,
    paint_generations: &PaintGenerationTracker,
) -> RecordedFrame {
    let mut recorder = SceneRecorder::default();
    let record = |recorder: &mut SceneRecorder| {
        record_surface_dag_frame_artifact_cached(
            arena,
            roots,
            property_trees,
            paint_generations,
            recorder,
        )
    };
    let first = record(&mut recorder);
    let walked_nodes = recorder.stats.walked_nodes;
    recorder.walk_everything_again();
    let second = record(&mut recorder);
    assert_eq!(
        recorder.stats,
        RecordingStats {
            walked_nodes,
            ..RecordingStats::default()
        }
    );
    assert_eq!(format!("{first:?}"), format!("{second:?}"));
    first
}

impl SceneRecorder {
    /// Keeps no subtree in the next frame.
    pub(crate) fn walk_everything_again(&mut self) {
        for (_, node) in self.nodes.iter_mut() {
            node.subtree.is_incomplete = true;
        }
    }

    /// The scene read back, which is what the nodes recorded.
    pub(crate) fn recorded_frame(&self, arena: &NodeArena, trees: &PropertyTrees) -> RecordedFrame {
        let mut chunks_by_segment = FxHashMap::default();
        for node in self.nodes.values() {
            let RecordedNode { before, after, .. } = node;
            let chunks = before.iter().chain(after);
            chunks_by_segment.extend(chunks.map(|chunk| (chunk.segment, &chunk.metadata)));
        }
        let mut frame = RecordedFrame::default();
        let shadows = self.outer_shadows.as_ref().map(|split| split.segment());
        for item in self.scene.paint_order() {
            match item {
                OrderItem::Segment(id) => {
                    let groups = self.scene.groups(id).unwrap();
                    if Some(id) == shadows {
                        assert_eq!(groups.clip, None);
                    } else if let Some(chunk) = chunks_by_segment.get(&id) {
                        assert_eq!(groups, groups_of(chunk));
                        frame.push_chunk(chunk);
                    } else {
                        assert_eq!(groups, GroupRefs::default());
                    }
                }
                OrderItem::Command(id) => {
                    let command = self.scene.command(id).unwrap();
                    let chunk = frame.chunks.last_mut().expect("commands are in chunks");
                    assert_eq!(
                        command.traits,
                        command_traits(chunk.owner, chunk.bounds, &command.params)
                    );
                    chunk.op_range.end += 1;
                    frame.ops.push(command.params.clone());
                }
            }
        }
        assert_eq!(frame.chunks.len(), self.chunk_count());
        assert_eq!(frame.ops.len(), self.scene.command_count());

        let mut noted = FxHashSet::default();
        let owners: Vec<_> = frame.chunks.iter().map(|chunk| chunk.owner).collect();
        for owner in owners {
            let mut new = Vec::new();
            let mut cursor = Some(owner);
            while let Some(owner) = cursor.filter(|owner| noted.insert(*owner)) {
                let is_root = self.roots.contains(&owner);
                cursor = arena.parent_of(owner).filter(|_| !is_root);
                new.push(PaintOwnerSnapshot {
                    owner,
                    parent: cursor,
                    child_clip: self.scene.child_clips().get(owner).copied(),
                });
            }
            frame.owner_nodes.extend(new.into_iter().rev());
        }
        frame.with_nodes(trees)
    }
}

impl RecordedFrame {
    /// Chunks with commands, each of whose owners is a root.
    pub(crate) fn from_chunks(chunks: impl IntoIterator<Item = RecordedChunk>) -> Self {
        let mut frame = Self::default();
        for RecordedChunk { metadata, ops } in chunks {
            frame.push_chunk(&metadata);
            frame.ops.extend(ops);
            let end = frame.ops.len();
            frame.chunks.last_mut().unwrap().op_range.end = end;
            let mut owners = frame.owner_nodes.iter();
            if owners.all(|node| node.owner != metadata.owner) {
                frame.owner_nodes.push(PaintOwnerSnapshot {
                    owner: metadata.owner,
                    parent: None,
                    child_clip: None,
                });
            }
        }
        frame
    }

    fn push_chunk(&mut self, chunk: &PaintChunkMetadata) {
        let start = self.ops.len();
        self.chunks.push(PaintChunk {
            id: chunk.id,
            owner: chunk.owner,
            op_range: start..start,
            frame: chunk.frame,
            bounds: chunk.bounds,
            properties: chunk.properties,
            content_revision: chunk.content_revision,
            payload_identity: chunk.payload_identity.clone(),
        });
    }

    /// With all nodes of `trees`, ordered by owner.
    pub(crate) fn with_nodes(self, trees: &PropertyTrees) -> Self {
        let clip = |id: &ClipNodeId| (id.owner, id.role == ClipNodeRole::ContentsClip);
        let clips = sorted(trees.clips.keys(), clip);
        let effects = sorted(trees.effects.keys(), |id| id.0);
        let transforms = sorted(trees.transforms.keys(), |id| id.0);
        let positions = sorted(trees.layout_positions.keys(), |id| id.0);
        let visuals = sorted(trees.visual_offsets.keys(), |id| id.0);
        let scrolls = sorted(trees.scrolls.keys(), |id| id.0);
        let snaps = sorted(trees.snaps.keys(), |id| id.0);
        let states = sorted(trees.states.iter().map(|(owner, _)| owner), |owner| *owner);
        Self {
            clip_nodes: nodes(clips, |id| trees.clip_node_snapshot_for(id)),
            effect_nodes: nodes(effects, |id| trees.effect_node_snapshot_for(id)),
            transform_nodes: nodes(transforms, |id| trees.transform_snapshot_for(id)),
            layout_position_nodes: nodes(positions, |id| trees.layout_position_snapshot_for(id)),
            visual_offset_nodes: nodes(visuals, |id| trees.visual_offset_snapshot_for(id)),
            scroll_nodes: nodes(scrolls, |id| trees.scroll_snapshot_for(id)),
            snap_nodes: nodes(snaps, |id| Some((id.0, *trees.snaps.get(&id)?))),
            owner_property_states: nodes(states, |owner| {
                let state = trees.node_state_for(owner)?;
                Some(OwnerPropertyState {
                    owner,
                    paint: state.paint,
                    descendants: state.descendants,
                })
            }),
            ..self
        }
    }
}

impl PaintChunk {
    pub(crate) fn metadata(&self) -> PaintChunkMetadata {
        PaintChunkMetadata {
            id: self.id,
            owner: self.owner,
            frame: self.frame,
            bounds: self.bounds,
            properties: self.properties,
            content_revision: self.content_revision,
            payload_identity: self.payload_identity.clone(),
        }
    }
}

fn sorted<'a, K: Copy + 'a, O: Ord>(
    ids: impl Iterator<Item = &'a K>,
    order: impl Fn(&K) -> O,
) -> Vec<K> {
    let mut ids: Vec<K> = ids.copied().collect();
    ids.sort_unstable_by_key(order);
    ids
}

fn nodes<K, N>(ids: Vec<K>, node: impl Fn(K) -> Option<N>) -> Vec<N> {
    let nodes = ids.into_iter().map(node);
    nodes.map(|node| node.expect("a node of its own")).collect()
}

/// The nodes of a [`RecordedFrame`], by id.
pub(crate) struct ArtifactProperties {
    transforms: FxHashMap<TransformNodeId, TransformNodeSnapshot>,
    clips: FxHashMap<ClipNodeId, ClipNodeSnapshot>,
    effects: FxHashMap<EffectNodeId, EffectNodeSnapshot>,
    scrolls: FxHashMap<ScrollNodeId, ScrollNodeSnapshot>,
    layout_positions: FxHashMap<LayoutPositionNodeId, LayoutPositionNodeSnapshot>,
    visual_offsets: FxHashMap<VisualOffsetNodeId, VisualOffsetNodeSnapshot>,
    snaps: FxHashMap<SnapNodeId, SnapNode>,
    paint_clips: FxHashMap<NodeKey, Option<ClipNodeId>>,
}

impl ArtifactProperties {
    pub(crate) fn new(artifact: &RecordedFrame) -> Self {
        let snaps: FxHashMap<_, _> = artifact.snap_nodes.iter().copied().collect();
        let snaps = artifact.owner_nodes.iter().map(|node| {
            let snap = snaps.get(&node.owner);
            let snap = SnapNode {
                parent: node.parent.map(SnapNodeId),
                frame: snap.and_then(|snap| snap.frame),
                points: snap.map_or([None; 2], |snap| snap.points),
            };
            (SnapNodeId(node.owner), snap)
        });
        Self {
            snaps: snaps.collect(),
            transforms: by_id(&artifact.transform_nodes, |node| node.id),
            clips: by_id(&artifact.clip_nodes, |node| node.id),
            effects: by_id(&artifact.effect_nodes, |node| node.id),
            scrolls: by_id(&artifact.scroll_nodes, |node| node.id),
            layout_positions: by_id(&artifact.layout_position_nodes, |node| node.id),
            visual_offsets: by_id(&artifact.visual_offset_nodes, |node| node.id),
            paint_clips: artifact
                .owner_property_states
                .iter()
                .map(|state| (state.owner, state.paint.clip))
                .collect(),
        }
    }

    /// The owners with other nodes than in `old`.
    pub(crate) fn written_since(&self, old: &Self) -> FxHashSet<NodeKey> {
        let changes = [
            changed(&self.transforms, &old.transforms, |id| id.0),
            changed(&self.clips, &old.clips, |id| id.owner),
            changed(&self.effects, &old.effects, |id| id.0),
            changed(&self.scrolls, &old.scrolls, |id| id.0),
            changed(&self.layout_positions, &old.layout_positions, |id| id.0),
            changed(&self.visual_offsets, &old.visual_offsets, |id| id.0),
            changed(&self.snaps, &old.snaps, |id| id.0),
            changed(&self.paint_clips, &old.paint_clips, |owner| *owner),
        ];
        changes.into_iter().flatten().collect()
    }
}

/// The owners of the entries that differ.
pub(crate) fn changed<K: Copy + Eq + std::hash::Hash, V: PartialEq>(
    new: &FxHashMap<K, V>,
    old: &FxHashMap<K, V>,
    owner: impl Fn(&K) -> NodeKey,
) -> Vec<NodeKey> {
    let ids = new.keys().chain(old.keys());
    let ids = ids.filter(|id| new.get(id) != old.get(id));
    ids.map(owner).collect()
}

fn by_id<K: Eq + std::hash::Hash, N: Copy>(nodes: &[N], id: impl Fn(&N) -> K) -> FxHashMap<K, N> {
    nodes.iter().map(|node| (id(node), *node)).collect()
}

impl PropertySource for ArtifactProperties {
    fn transform(&self, id: TransformNodeId) -> Option<TransformNodeSnapshot> {
        self.transforms.get(&id).copied()
    }

    fn clip(&self, id: ClipNodeId) -> Option<ClipNodeSnapshot> {
        self.clips.get(&id).copied()
    }

    fn effect(&self, id: EffectNodeId) -> Option<EffectNodeSnapshot> {
        self.effects.get(&id).copied()
    }

    fn scroll(&self, id: ScrollNodeId) -> Option<ScrollNodeSnapshot> {
        self.scrolls.get(&id).copied()
    }

    fn layout_position(&self, id: LayoutPositionNodeId) -> Option<LayoutPositionNodeSnapshot> {
        self.layout_positions.get(&id).copied()
    }

    fn visual_offset(&self, id: VisualOffsetNodeId) -> Option<VisualOffsetNodeSnapshot> {
        self.visual_offsets.get(&id).copied()
    }

    fn snap(&self, id: SnapNodeId) -> Option<SnapNode> {
        self.snaps.get(&id).copied()
    }

    fn paint_clip(&self, owner: NodeKey) -> Option<Option<ClipNodeId>> {
        self.paint_clips.get(&owner).copied()
    }
}
