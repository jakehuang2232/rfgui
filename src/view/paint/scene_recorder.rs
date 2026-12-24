//! Records what every node draws into the frame graph's scene, which lives as
//! long as the viewport.
//!
//! A node owns one segment. In it come, in paint order, the commands of its
//! first chunk, a segment for each further one, and the segments of its
//! children. Nodes that paint in the root's late phase have theirs after all
//! others. A subtree whose recording would come out the same is not walked,
//! and its segment stays as it is.

use std::sync::Arc;

use rustc_hash::FxHashSet;

use super::{PaintChunkMetadata, PaintOp, PaintRecordingContext};
use crate::view::compositor::property_tree::PropertyStoreStamp;
use crate::view::compositor::property_tree::observed_map::Stamp;
use crate::view::compositor::{PaintGenerationTracker, PropertyTrees};
use crate::view::frame_graph::scene::delta::SceneDelta;
use crate::view::frame_graph::scene::{CommandId, Scene, SegmentId};
use crate::view::frame_graph::schedule::command::ContentVersion;
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::node_map::NodeMap;
use inputs::Inputs;
use long_list::ChildList;
use outer_shadows::OuterShadows;
use subtree::Subtrees;
use walk::{Above, Parent, Walk};

pub(crate) mod draw;
#[cfg(test)]
pub(crate) mod flat_scene;
mod inputs;
mod long_list;
mod outer_shadows;
#[cfg(test)]
pub(crate) mod recorded_frame;
mod segments;
mod subtree;
#[cfg(test)]
mod tests;
pub(crate) mod traits;
mod walk;

#[derive(Default)]
pub(crate) struct SceneRecorder {
    scene: Scene<PaintOp>,
    nodes: NodeMap<NodeKey, RecordedNode>,
    /// The nodes right under the scene's root, in paint order.
    top: Vec<NodeKey>,
    roots: Vec<NodeKey>,
    subtrees: Subtrees,
    outer_shadows: Option<OuterShadows>,
    last_content: ContentVersion,
    chunk_count: usize,
    frame: u64,
    last: Option<LastFrame>,
    pub(crate) stats: RecordingStats,
}

/// The stores, as the last frame saw them.
struct LastFrame {
    arena: Arc<()>,
    /// The arena's clock, before the walk.
    mutation: u64,
    properties: PropertyStoreStamp,
    generations: Stamp,
}

/// How much work the last frame was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RecordingStats {
    /// The nodes looked at, but not into: their subtrees are unchanged.
    pub(crate) kept_subtrees: usize,
    /// The nodes asked what they draw.
    pub(crate) walked_nodes: usize,
    /// Those of them asked for their commands.
    pub(crate) recorded_nodes: usize,
}

#[cfg(feature = "renderer-test-support")]
impl RecordingStats {
    /// The nodes looked at whose commands stay.
    pub(crate) fn replays(&self) -> usize {
        self.kept_subtrees + self.walked_nodes - self.recorded_nodes
    }
}

#[derive(Default)]
struct RecordedNode {
    /// `None` under the scene's root.
    parent: Option<NodeKey>,
    /// The frame that last came by.
    seen: u64,
    /// `None` when nothing of the subtree is drawn.
    segment: Option<SegmentId>,
    before: Vec<RecordedPhaseChunk>,
    after: Vec<RecordedPhaseChunk>,
    /// Those walked, in paint order.
    children: Box<[NodeKey]>,
    /// What became of them, if they are many.
    long_list: Option<Box<ChildList>>,
    has_child_clip: bool,
    /// Where the node is among the children of its parent, if they are many.
    index: u32,
    inputs: Inputs,
    /// The frame in which something changed that a recording below may
    /// depend on.
    structure_changed: u64,
    subtree: SubtreeFlags,
}

/// The first one before the children has its commands right in the node's
/// segment; any other has its own.
struct RecordedPhaseChunk {
    segment: SegmentId,
    metadata: PaintChunkMetadata,
    commands: Vec<CommandId>,
}

/// About a node and everything below it, but for what paints in the late
/// phase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SubtreeFlags {
    /// Something is left out, and is tried again in every frame.
    is_incomplete: bool,
    /// Something is in viewport coordinates, which change with every move.
    is_in_viewport: bool,
}

impl SubtreeFlags {
    fn add(&mut self, other: Self) {
        self.is_incomplete |= other.is_incomplete;
        self.is_in_viewport |= other.is_in_viewport;
    }
}

impl SceneRecorder {
    pub(crate) fn scene(&self) -> &Scene<PaintOp> {
        &self.scene
    }

    /// What recording changed since the last call.
    pub(crate) fn take_deltas(&mut self) -> Vec<SceneDelta> {
        self.scene.take_deltas()
    }

    pub(crate) fn chunk_count(&self) -> usize {
        self.chunk_count
    }

    /// Makes the scene what the nodes below `roots` draw. Each node in
    /// `left_out` is skipped with its subtree, and so is each node found
    /// unable to paint, which is added to `left_out`; the rest of the frame
    /// always records.
    pub(crate) fn record(
        &mut self,
        arena: &NodeArena,
        roots: &[NodeKey],
        properties: &PropertyTrees,
        generations: &PaintGenerationTracker,
        left_out: &mut FxHashSet<NodeKey>,
    ) {
        let _profile = super::work_profile::scope("record_scene");
        let _walk = super::coverage_walk::begin();
        self.frame += 1;
        self.stats = RecordingStats::default();
        let identity = arena.mutation_identity();
        if let Some(last) = &self.last
            && !Arc::ptr_eq(&last.arena, &identity)
        {
            // The same keys name other nodes.
            self.clear();
        }
        let last_mutation = self.last.as_ref().map(|last| last.mutation);
        self.subtrees.begin(arena, self.frame, last_mutation);
        let are_new = self.roots != roots;
        let touched = self.touched(arena, properties, generations, left_out);
        self.last = Some(LastFrame {
            arena: identity,
            mutation: arena.mutation_clock(),
            properties: properties.property_store_stamp(),
            generations: generations.generation_store_stamp(),
        });
        let (top, first_late) = self.top_nodes(arena, roots);
        self.roots = roots.to_vec();
        let old_top = std::mem::take(&mut self.top);
        self.forget_missing(None, &old_top, &top);

        let segment = self.scene.root();
        let mut walk = Walk {
            recorder: self,
            arena,
            properties,
            generations,
            touched,
            last_mutation,
            left_out,
        };
        let context = PaintRecordingContext::default();
        let mut after = None;
        for (index, &key) in top.iter().enumerate() {
            let is_late = index >= first_late;
            if is_late && walk.has_left_out_ancestor(key) {
                // It paints under its ancestors' properties.
                walk.recorder.forget_child(key, None);
                continue;
            }
            let mut above = Above {
                is_changed: are_new,
                is_tracked: true,
            };
            let late = is_late.then(|| walk.look_above(key, &mut above));
            let parent = Parent {
                key: None,
                segment,
                above,
                late,
            };
            walk.visit(key, &parent, &context, &mut after);
        }
        self.top = top;
        if self.sync_outer_shadows(properties).is_err() {
            self.outer_shadows = None;
        }
        super::work_profile::count("record_kept_subtrees", self.stats.kept_subtrees);
        super::work_profile::count("record_walked_nodes", self.stats.walked_nodes);
        super::work_profile::count("record_recorded_nodes", self.stats.recorded_nodes);
    }

    /// The roots, then everything that paints in the late phase, and where
    /// that starts.
    fn top_nodes(&mut self, arena: &NodeArena, roots: &[NodeKey]) -> (Vec<NodeKey>, usize) {
        let mut top = Vec::with_capacity(roots.len());
        top.extend(roots.iter().filter(|root| !paints_late(arena, **root)));
        let first_late = top.len();
        for &root in roots {
            top.extend_from_slice(&self.subtrees.observe(arena, root).late);
        }
        (top, first_late)
    }

    fn clear(&mut self) {
        for key in std::mem::take(&mut self.top) {
            self.forget_child(key, None);
        }
        self.subtrees = Subtrees::default();
        self.roots.clear();
        self.last = None;
    }

    /// Takes those of the `old` children of `parent` that are not among the
    /// `new` ones out of the scene. They leave before anything is placed, so
    /// that what stays keeps its neighbours and does not look moved.
    fn forget_missing(&mut self, parent: Option<NodeKey>, old: &[NodeKey], new: &[NodeKey]) {
        if old == new {
            return;
        }
        let new: FxHashSet<_> = new.iter().collect();
        for key in old.iter().filter(|key| !new.contains(key)) {
            self.forget_child(*key, parent);
        }
    }

    /// Takes `key` and everything below it out of the scene, unless it has
    /// found another parent already.
    fn forget_child(&mut self, key: NodeKey, parent: Option<NodeKey>) {
        let Some(node) = self.nodes.get(&key).filter(|node| node.parent == parent) else {
            return;
        };
        if let Some(segment) = node.segment {
            // It is there: only this takes it away.
            let _ = self.scene.remove_segment(segment);
        }
        let mut gone = vec![(key, parent)];
        while let Some((key, parent)) = gone.pop() {
            if self
                .nodes
                .get(&key)
                .is_none_or(|node| node.parent != parent)
            {
                continue;
            }
            let node = self.nodes.remove(&key).unwrap_or_default();
            self.chunk_count -= node.before.len() + node.after.len();
            if node.has_child_clip {
                self.scene.set_child_clip(key, None);
            }
            self.outer_shadows.take_if(|shadows| shadows.owner == key);
            gone.extend(node.children.iter().map(|child| (*child, Some(key))));
        }
    }
}

/// Whether the node paints after everything that does not, under the root.
fn paints_late(arena: &NodeArena, key: NodeKey) -> bool {
    let node = arena.get(key);
    node.is_some_and(|node| node.element.is_deferred_to_root_viewport_render())
}
