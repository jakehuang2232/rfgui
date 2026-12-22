//! A scene made from recordings that were changed by hand. There is a segment
//! for every chunk, none in another.

use super::recorded_frame::RecordedFrame;
use super::segments::{groups_of, place, regroup};
use super::{RecordedNode, RecordedPhaseChunk, SceneRecorder};
use crate::view::frame_graph::scene::Scene;
use crate::view::frame_graph::scene::delta::SceneDelta;
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::node_arena::NodeKey;
use crate::view::paint::PaintOp;

#[derive(Default)]
pub(crate) struct FlatScene {
    /// Its nodes are only there for the outer shadows.
    recorder: SceneRecorder,
    chunks: Vec<RecordedPhaseChunk>,
    child_clips: Vec<NodeKey>,
}

impl FlatScene {
    pub(crate) fn scene(&self) -> &Scene<PaintOp> {
        self.recorder.scene()
    }

    /// Makes the scene that of `frame`. Chunks are found again by their id.
    pub(crate) fn update(
        &mut self,
        frame: &RecordedFrame,
        properties: &impl PropertySource,
    ) -> Vec<SceneDelta> {
        let recorder = &mut self.recorder;
        for (owner, mut node) in std::mem::take(&mut recorder.nodes) {
            recorder.join_outer_shadows(owner, &node).unwrap();
            self.chunks.append(&mut node.before);
        }
        let mut old = std::mem::take(&mut self.chunks);
        old.retain(|old| {
            let stays = frame.chunks.iter().any(|new| new.id == old.metadata.id);
            if !stays {
                recorder.scene.remove_segment(old.segment).unwrap();
            }
            stays
        });
        let root = recorder.scene.root();
        let mut after = None;
        for new in &frame.chunks {
            let metadata = new.metadata();
            let groups = groups_of(&metadata);
            let known = old.iter().position(|old| old.metadata.id == new.id);
            let mut chunk = match known {
                Some(index) => old.remove(index),
                None => RecordedPhaseChunk {
                    segment: recorder.scene.insert_segment(root, after, groups).unwrap(),
                    metadata: metadata.clone(),
                    commands: Vec::new(),
                },
            };
            chunk.metadata = metadata;
            regroup(&mut recorder.scene, chunk.segment, groups).unwrap();
            place(&mut recorder.scene, chunk.segment, root, &mut after).unwrap();
            let ops = frame.ops[new.op_range.clone()].to_vec();
            recorder.sync_commands(&mut chunk, ops).unwrap();
            self.chunks.push(chunk);
        }

        for owner in self.child_clips.drain(..) {
            if frame.owner_nodes.iter().all(|node| node.owner != owner) {
                recorder.scene.set_child_clip(owner, None);
            }
        }
        for node in &frame.owner_nodes {
            recorder.scene.set_child_clip(node.owner, node.child_clip);
            self.child_clips.push(node.owner);
        }

        recorder.chunk_count = self.chunks.len();
        recorder.roots.clear();
        if let [chunk] = &self.chunks[..] {
            let owner = chunk.metadata.owner;
            let node = RecordedNode {
                before: std::mem::take(&mut self.chunks),
                ..RecordedNode::default()
            };
            recorder.nodes.insert(owner, node);
            recorder.roots.push(owner);
        }
        recorder.sync_outer_shadows(properties).unwrap();
        recorder.take_deltas()
    }
}
