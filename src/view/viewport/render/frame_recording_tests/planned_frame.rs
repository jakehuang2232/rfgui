//! Frames recorded and planned as a viewport does it, without a GPU.

use rustc_hash::FxHashSet;

use super::*;
use crate::view::frame_graph::scene::OrderItem;
use crate::view::frame_graph::scene::planner::{Properties, ScenePlanner};
use crate::view::frame_graph::scene::targets::{Entry, Targets};
use crate::view::frame_graph::scene::view::View;
use crate::view::paint::scene_adapter::SceneAdapter;
use crate::view::paint::scene_adapter::traits::fades_exactly;
use crate::view::paint::{PaintArtifact, RecordingCache, record_frame_artifact};

/// What a viewport keeps from frame to frame.
#[derive(Default)]
pub(in crate::view::viewport::render) struct FrameRecorder {
    pub cache: RecordingCache,
    adapter: SceneAdapter,
    planner: ScenePlanner,
}

pub(in crate::view::viewport::render) struct PlannedFrame {
    pub artifact: PaintArtifact,
    /// By the recording.
    pub left_out: FxHashSet<NodeKey>,
    /// By the plan.
    pub excluded: FxHashSet<NodeKey>,
    /// Who drew each command of the scene, in paint order.
    pub recorded: Vec<NodeKey>,
    /// Who drew each command that gets drawn, in the order it is drawn.
    pub drawn: Vec<NodeKey>,
    /// Transforms and opacities something is painted in.
    pub groups: usize,
    /// Whether the scene differs from the frame before.
    pub changed: bool,
}

impl FrameRecorder {
    pub(in crate::view::viewport::render) fn frame(
        &mut self,
        arena: &NodeArena,
        roots: &[NodeKey],
        properties: &PropertyTrees,
        generations: &PaintGenerationTracker,
        scale: f32,
    ) -> PlannedFrame {
        let mut left_out = FxHashSet::default();
        let artifact = record_frame_artifact(
            arena,
            roots,
            properties,
            generations,
            Some(&mut self.cache),
            &mut left_out,
        );
        let update = self.adapter.update(&artifact, properties);
        assert_eq!(update.problems, []);
        let view = View {
            scale,
            host_offset: [0.0; 2],
            incoming_scissor: None,
            target_size: [320.0, 240.0].map(|side| (side * scale) as u32),
            max_texture_dimension: wgpu::Limits::default().max_texture_dimension_2d,
        };
        let scene = self.adapter.scene();
        let nodes = Properties {
            nodes: properties,
            written: None,
        };
        self.planner
            .plan(scene, &update.deltas, nodes, &view, fades_exactly);

        let mut owner = None;
        let mut commands = Vec::new();
        for item in scene.paint_order() {
            match item {
                OrderItem::Segment(id) => owner = scene.groups(id).unwrap().snap,
                OrderItem::Command(id) => commands.push((id, owner.expect("a chunk's owner").0)),
            }
        }
        let owner_of = |id| commands.iter().find(|(it, _)| *it == id).unwrap().1;
        let excluded = self.planner.isolation().excluded.iter();
        let excluded = excluded.map(|it| scene.groups(it.segment).unwrap().snap.unwrap().0);
        let targets = self.planner.targets();
        let mut drawn = Vec::new();
        draw_order(targets, &targets.root.entries, &mut |draw| {
            drawn.push(owner_of(draw))
        });
        PlannedFrame {
            left_out,
            excluded: excluded.collect(),
            recorded: commands.iter().map(|(_, owner)| *owner).collect(),
            drawn,
            groups: self.planner.isolation().sections.len(),
            changed: !update.deltas.is_empty(),
            artifact,
        }
    }
}

fn draw_order(
    targets: &Targets,
    entries: &[Entry],
    draw: &mut impl FnMut(crate::view::frame_graph::scene::CommandId),
) {
    for entry in entries {
        match entry {
            Entry::Draw(it) => draw(it.command),
            Entry::PushMask(_) | Entry::PopMask(_) => {}
            Entry::Layer(layer) => draw_order(targets, &layer.entries, draw),
            Entry::Composite(composite) => {
                let mut all = targets.targets.iter();
                let target = all.find(|it| it.key == composite.target).unwrap();
                draw_order(targets, &target.entries.entries, draw);
            }
        }
    }
}

impl PlannedFrame {
    /// Nothing was left out, and every command is drawn once, in order.
    pub(in crate::view::viewport::render) fn assert_complete(&self, label: &str) {
        self.assert_complete_except(label, |_| false);
    }

    /// The same, but what `is_hidden` draws does not show.
    pub(in crate::view::viewport::render) fn assert_complete_except(
        &self,
        label: &str,
        is_hidden: impl Fn(NodeKey) -> bool,
    ) {
        assert!(self.left_out.is_empty(), "{label}: {:?}", self.left_out);
        assert!(self.excluded.is_empty(), "{label}: {:?}", self.excluded);
        assert_eq!(self.recorded.len(), self.artifact.ops.len(), "{label}");
        let shown = self.recorded.iter().copied();
        let shown: Vec<_> = shown.filter(|owner| !is_hidden(*owner)).collect();
        assert_eq!(self.drawn, shown, "{label}");
    }
}
