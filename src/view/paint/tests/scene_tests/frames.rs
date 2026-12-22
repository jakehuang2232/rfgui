//! Frames planned on from the one before, against frames planned from scratch.

use glam::{Mat4, Vec2, Vec3};

use super::targets_tests::random_tree;
use super::*;
use crate::view::frame_graph::scene::planner::{Properties, ScenePlanner};
use crate::view::frame_graph::scene::targets::Targets;
use crate::view::frame_graph::scene::view::View;
use crate::view::paint::RETAINED_CHILD_MASK_SLOT;
use crate::view::paint::scene_adapter::recorded_frame::ArtifactProperties;
use crate::view::paint::scene_adapter::traits::fades_exactly;

/// A scene and what is kept of it.
#[derive(Default)]
pub(in crate::view::paint::tests) struct PlannedScene {
    adapter: SceneAdapter,
    planner: ScenePlanner,
    properties: Option<ArtifactProperties>,
}

impl PlannedScene {
    /// Checks on the way that it does not matter what was kept.
    pub(in crate::view::paint::tests) fn update(
        &mut self,
        artifact: &RecordedFrame,
        view: &View,
    ) -> (&Scene<PaintOp>, &Targets) {
        let nodes = ArtifactProperties::new(artifact);
        let update = self.adapter.update(artifact, &nodes);
        assert_eq!(update.problems, []);
        let scene = self.adapter.scene();
        let written = self.properties.as_ref().map(|old| nodes.written_since(old));
        let properties = Properties {
            nodes: &nodes,
            written: written.as_ref(),
        };
        self.planner
            .plan(scene, &update.deltas, properties, view, fades_exactly);

        let mut fresh = ScenePlanner::default();
        let properties = Properties {
            nodes: &nodes,
            written: None,
        };
        fresh.plan(scene, &[], properties, view, fades_exactly);
        assert_eq!(self.planner.isolation(), fresh.isolation());
        assert_eq!(self.planner.targets(), fresh.targets());
        self.properties = Some(nodes);
        (scene, self.planner.targets())
    }
}

/// Keeps every chunk in a block of its own, as recordings do.
pub(in crate::view::paint::tests) fn split_into_blocks(artifact: &mut RecordedFrame) {
    let chunks = std::mem::take(&mut artifact.chunks);
    for chunk in chunks {
        artifact.chunks.append_shared([chunk].into());
    }
}

/// Something one of the frames of an animation does to a recording.
pub(in crate::view::paint::tests) fn change(artifact: &mut RecordedFrame, random: &mut Random) {
    let whole = random.one_in(2);
    let delta = [(); 2].map(|()| {
        let distance = random.below(80) as f32 - 40.0;
        if whole { distance } else { distance * 0.37 }
    });
    assert!(!artifact.layout_position_nodes.is_empty());
    match random.below(8) {
        0 | 1 if !artifact.transform_nodes.is_empty() => {
            let index = random.below(artifact.transform_nodes.len());
            let matrix = &mut artifact.transform_nodes[index].local_matrix;
            *matrix = Mat4::from_translation(Vec3::new(delta[0], delta[1], 0.0)) * *matrix;
        }
        2 if !artifact.effect_nodes.is_empty() => {
            let index = random.below(artifact.effect_nodes.len());
            artifact.effect_nodes[index].opacity = 0.2 + random.below(6) as f32 * 0.15;
        }
        3 => change_chunks(artifact, |blocks| {
            let index = random.below(blocks.len());
            // A mask would lose its other end.
            if blocks.len() > 2 && blocks[index][0].id.slot != RETAINED_CHILD_MASK_SLOT {
                blocks.remove(index);
            }
        }),
        4 => change_chunks(artifact, |blocks| {
            let index = random.below(blocks.len() - 1);
            let is_mask = |index: usize| blocks[index][0].id.slot == RETAINED_CHILD_MASK_SLOT;
            if !is_mask(index) && !is_mask(index + 1) {
                blocks.swap(index, index + 1);
            }
        }),
        5 => change_chunks(artifact, |blocks| {
            let index = random.below(blocks.len());
            let mut chunk = blocks[index][0].clone();
            chunk.content_revision.self_paint_revision += 1;
            if random.one_in(2) {
                chunk.bounds.width += delta[0].abs();
            }
            blocks[index] = [chunk].into();
        }),
        6 => {
            let index = random.below(artifact.owner_nodes.len());
            let snap = &mut artifact.owner_nodes[index].snap;
            snap.points_bits[0] = Some(delta.map(f32::to_bits));
        }
        _ => {
            let index = random.below(artifact.layout_position_nodes.len());
            let node = &mut artifact.layout_position_nodes[index];
            node.translation_at_scroll_zero += Vec2::from(delta);
        }
    }
}

fn change_chunks(
    artifact: &mut RecordedFrame,
    change: impl FnOnce(&mut Vec<std::sync::Arc<[PaintChunk]>>),
) {
    let mut blocks = std::mem::take(&mut artifact.chunks).into_blocks();
    assert!(blocks.iter().all(|block| block.len() == 1));
    change(&mut blocks);
    for block in blocks {
        artifact.chunks.append_shared(block);
    }
}

#[test]
fn it_does_not_matter_what_was_kept() {
    for seed in 0..60 {
        let mut random = Random(seed);
        let mut recorded = random_tree(&mut random);
        split_into_blocks(&mut recorded);
        let mut scene = PlannedScene::default();
        let mut artifact = recorded.clone();
        for frame in 0..30 {
            if random.one_in(5) {
                artifact = recorded.clone();
            }
            for _ in 0..random.below(3) {
                change(&mut artifact, &mut random);
            }
            let scale = if frame > 20 { 1.5 } else { 1.0 };
            scene.update(&artifact, &view(scale, [0.0; 2], None));
        }
    }
}

#[test]
fn only_changed_blocks_are_compared() {
    let mut artifact = random_tree(&mut Random(3));
    split_into_blocks(&mut artifact);
    let mut adapter = SceneAdapter::default();
    let mut compared = |artifact: &RecordedFrame| {
        let before = adapter.compared_chunks;
        assert_eq!(
            adapter.update(artifact, &PropertyTrees::default()).problems,
            []
        );
        adapter.compared_chunks - before
    };
    let all = artifact.chunks.len();
    assert_eq!(compared(&artifact), all);
    assert_eq!(compared(&artifact.clone()), 0);
    change_chunks(&mut artifact, |blocks| {
        let mut chunk = blocks[2][0].clone();
        chunk.content_revision.self_paint_revision += 1;
        blocks[2] = [chunk].into();
    });
    assert_eq!(compared(&artifact), 1);
    change_chunks(&mut artifact, |blocks| blocks.swap(0, 1));
    assert_eq!(compared(&artifact), all);
}
