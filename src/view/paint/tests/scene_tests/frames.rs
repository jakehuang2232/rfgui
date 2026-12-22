//! Frames planned on from the one before, against frames planned from scratch.

use glam::{Mat4, Vec2, Vec3};

use super::targets_tests::random_tree;
use super::*;
use crate::view::frame_graph::scene::planner::{Properties, ScenePlanner};
use crate::view::frame_graph::scene::targets::Targets;
use crate::view::frame_graph::scene::view::View;
use crate::view::paint::scene_recorder::recorded_frame::ArtifactProperties;
use crate::view::paint::scene_recorder::traits::fades_exactly;

/// A scene and what is kept of it.
#[derive(Default)]
pub(in crate::view::paint::tests) struct PlannedScene {
    flat: FlatScene,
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
        let deltas = self.flat.update(artifact, &nodes);
        let scene = self.flat.scene();
        let written = self.properties.as_ref().map(|old| nodes.written_since(old));
        let properties = Properties {
            nodes: &nodes,
            written: written.as_ref(),
        };
        self.planner
            .plan(scene, &deltas, properties, view, fades_exactly);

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
        3 => {
            let index = random.below(artifact.chunks.len());
            if artifact.chunks.len() > 2 {
                artifact.chunks.remove(index);
            }
        }
        4 => {
            let index = random.below(artifact.chunks.len() - 1);
            artifact.chunks.swap(index, index + 1);
        }
        5 => {
            let index = random.below(artifact.chunks.len());
            let chunk = &mut artifact.chunks[index];
            chunk.content_revision.self_paint_revision += 1;
            if random.one_in(2) {
                chunk.bounds.width += delta[0].abs();
            }
        }
        6 => {
            let index = random.below(artifact.owner_nodes.len());
            let owner = &mut artifact.owner_nodes[index];
            let key = owner.owner;
            if random.one_in(4) {
                owner.child_clip = None;
            }
            let mut nodes = artifact.snap_nodes.iter_mut();
            let (_, node) = nodes.find(|(owner, _)| *owner == key).unwrap();
            node.points[0] = Some(delta);
        }
        _ => {
            let index = random.below(artifact.layout_position_nodes.len());
            let node = &mut artifact.layout_position_nodes[index];
            node.translation_at_scroll_zero += Vec2::from(delta);
        }
    }
}

#[test]
fn it_does_not_matter_what_was_kept() {
    for seed in 0..60 {
        let mut random = Random(seed);
        let recorded = random_tree(&mut random);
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
