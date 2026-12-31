//! Records, plans and draws the scene, frame after frame.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{SurfaceDiagnostic, Viewport};
use crate::view::compositor::property_tree::PropertyStoreStamp;
use crate::view::debug::{DebugSurfaceAction, DebugSurfaceKind};
use crate::view::frame_graph::render_command::report_left_out;
use crate::view::frame_graph::scene::isolate::LayerGroup;
use crate::view::frame_graph::scene::planner::{Properties, ScenePlanner};
use crate::view::frame_graph::scene::targets::Entry;
use crate::view::frame_graph::scene::targets::backdrops::Backdrops;
use crate::view::frame_graph::scene::targets::draw::target_texture;
use crate::view::frame_graph::scene::targets::drawn_lists::DrawnLists;
use crate::view::frame_graph::scene::targets::formats::{TargetFormats, WideTargets};
use crate::view::frame_graph::scene::targets::retain::TargetUse;
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::texture_resource::TextureHandle;
use crate::view::frame_graph::{FrameGraph, TextureDesc};
use crate::view::node_arena::NodeKey;
use crate::view::paint::PaintOp;
use crate::view::paint::scene_recorder::SceneRecorder;
use crate::view::paint::scene_recorder::draw::draw_scene;
use crate::view::paint::scene_recorder::traits::fades_exactly;

/// What the outputs of GPU sources and the scene's targets may take between
/// frames. What does not fit is still drawn, every frame, into a texture for
/// that frame. This is not a cap on all GPU memory.
const KEPT_TARGET_BYTES: u64 = 128 * 1024 * 1024;

/// The scene of a viewport. What the viewport keeps of its targets is about
/// this scene, so it never gets another one.
#[derive(Default)]
pub(super) struct SceneFrames {
    pub recorder: SceneRecorder,
    planner: ScenePlanner,
    /// Of the planned frame.
    wide: WideTargets,
    /// Of the property trees, when the last frame was planned.
    properties: Option<PropertyStoreStamp>,
}

/// How much a frame recorded.
#[derive(Clone, Copy, Default)]
pub(super) struct RecordedPaint {
    pub chunks: usize,
    pub ops: usize,
    /// Whether it shows a color that sRGB does not have.
    pub exceeds_srgb: bool,
}

impl Viewport {
    pub(crate) fn drawn_lists(&mut self) -> (&mut DrawnLists, &mut Backdrops) {
        (&mut self.frame.drawn_lists, &mut self.frame.backdrops)
    }

    fn scene_view(&self) -> View {
        View {
            scale: self.scale_factor,
            host_offset: [0.0; 2],
            incoming_scissor: None,
            target_size: self.surface_size().into(),
            max_texture_dimension: self.max_texture_dimension_2d(),
        }
    }

    /// Records the paint below `roots` and plans what to draw. A node whose
    /// paint inputs are incomplete is left out with its subtree. The caches
    /// only save work.
    pub(super) fn plan_scene(&mut self, roots: &[NodeKey]) -> RecordedPaint {
        #[cfg(feature = "frame-profiling")]
        self.profile_frame_phase("record");
        let mut left_out = FxHashSet::default();
        self.compositor.scene_frames.recorder.record(
            &self.scene.node_arena,
            roots,
            &self.compositor.property_trees,
            &self.compositor.paint_generations,
            &mut left_out,
        );
        #[cfg(feature = "frame-profiling")]
        self.profile_frame_phase("plan");
        let view = self.scene_view();
        let nodes = &self.compositor.property_trees;
        let SceneFrames {
            recorder,
            planner,
            properties,
            wide,
        } = &mut self.compositor.scene_frames;
        let deltas = recorder.take_deltas();
        let last = properties.replace(nodes.property_store_stamp());
        let written = last.and_then(|last| nodes.property_writes_since(&last));
        let properties = Properties {
            nodes,
            written: written.as_deref(),
        };
        let scene = recorder.scene();
        planner.plan(scene, &deltas, properties, &view, fades_exactly);
        *wide = WideTargets::of(scene, planner.targets());
        let recorded = RecordedPaint {
            chunks: recorder.chunk_count(),
            ops: scene.command_count(),
            exceeds_srgb: wide.root,
        };
        let excluded = planner.isolation().excluded.iter();
        let excluded: Vec<_> = excluded.map(|it| format!("{it:?}")).collect();
        for problem in excluded {
            report_left_out(self, "paint", &problem);
        }
        self.report_left_out_paint(&left_out);
        recorded
    }

    /// Draws the planned scene over `clear`, premultiplied, and returns the
    /// root target. `None` if the surface shows the same already.
    pub(super) fn draw_planned_scene(
        &mut self,
        graph: &mut FrameGraph,
        clear: [f32; 4],
    ) -> Option<TextureHandle> {
        let view = self.scene_view();
        let [width, height] = view.target_size;
        let wide = std::mem::take(&mut self.compositor.scene_frames.wide);
        let formats = TargetFormats::new(
            self.surface_format(),
            self.offscreen_format(),
            self.extended_format(),
            wide,
        );
        // The viewport's own scale is not declared: a target that does can
        // not be the surface.
        let desc = TextureDesc::new(width, height, formats.root, wgpu::TextureDimension::D2);
        let color = graph.declare_texture::<()>(desc).handle()?;
        let root = graph.add_target(color, clear.map(f64::from));
        let is_kept = self.surface_shows_last_scene(clear);

        let frames = std::mem::take(&mut self.compositor.scene_frames);
        let uses = draw_scene(
            graph,
            self,
            frames.recorder.scene(),
            frames.planner.targets(),
            &view,
            (root, &formats, is_kept),
            KEPT_TARGET_BYTES,
        );
        if let Some(uses) = &uses
            && (self.surface_diagnostics_requested()
                || cfg!(any(test, feature = "renderer-test-support")))
        {
            let diagnostics = self.diagnose_targets(graph, &frames, uses, &formats);
            self.record_surface_diagnostics(diagnostics);
        }
        self.compositor.scene_frames = frames;
        uses.map(|_| color)
    }

    /// Whether the surface still shows the last scene drawn, on the same
    /// background and with nothing else on it.
    fn surface_shows_last_scene(&self, clear: [f32; 4]) -> bool {
        self.frame.shown_background == Some(clear)
            && !self.frame.draw_required
            && !self.debug_overlay_enabled()
            && !self.frame.retained_auto_report_pending
    }

    /// Each target the frame shows and what it does with it, then each GPU
    /// source that something drawn shows.
    fn diagnose_targets(
        &self,
        graph: &FrameGraph,
        frames: &SceneFrames,
        uses: &[TargetUse],
        formats: &TargetFormats,
    ) -> Vec<SurfaceDiagnostic> {
        let targets = frames.planner.targets();
        let scene = frames.recorder.scene();
        let mut diagnostics = Vec::new();
        let mut drawn = vec![targets.root.entries.as_slice()];
        for (index, (target, target_use)) in targets.targets.iter().zip(uses).enumerate() {
            let (action, texture) = match *target_use {
                TargetUse::Skip => continue,
                TargetUse::Draw(Some(texture)) => (DebugSurfaceAction::Reraster, Some(texture)),
                TargetUse::Draw(None) => (DebugSurfaceAction::Transient, None),
                TargetUse::Reuse(texture) => (DebugSurfaceAction::Reuse, Some(texture)),
            };
            if action != DebugSurfaceAction::Reuse {
                drawn.push(&target.entries.entries);
            }
            diagnostics.push(SurfaceDiagnostic {
                owner: target.key.group.owner(),
                kind: match target.key.group {
                    LayerGroup::Transform(_) => DebugSurfaceKind::Transform,
                    LayerGroup::Effect(_) => DebugSurfaceKind::Effect,
                },
                action,
                key: texture.map(Into::into),
                desc: target_texture(&target.raster, formats.of(index)),
                scale_factor: target.raster.scale,
            });
        }

        let mut sources = FxHashSet::default();
        while let Some(entries) = drawn.pop() {
            for entry in entries {
                match entry {
                    Entry::Draw(draw) => {
                        if let Some(command) = scene.command(draw.command)
                            && let PaintOp::PreparedGpu(op) = &command.params
                        {
                            sources.insert(op.source.id.get());
                        }
                    }
                    Entry::Layer(layer) => drawn.push(&layer.entries),
                    Entry::PushMask(_) | Entry::PopMask(_) | Entry::Composite(_) => {}
                }
            }
        }
        if sources.is_empty() {
            return diagnostics;
        }
        let nodes = self.scene.node_arena.iter();
        let owners: FxHashMap<_, _> = nodes
            .filter_map(|(key, node)| {
                Some((node.element.prepared_gpu_paint_source()?.id.get(), key))
            })
            .collect();
        let mut sources: Vec<_> = sources.into_iter().collect();
        sources.sort_unstable();
        for id in sources {
            let (Some(&owner), Some(source)) =
                (owners.get(&id), graph.planned_gpu_paint_source(id))
            else {
                continue;
            };
            let is_transient = graph.gpu_paint_source_is_transient(id);
            diagnostics.push(SurfaceDiagnostic {
                owner,
                kind: DebugSurfaceKind::GpuSource,
                action: if is_transient {
                    DebugSurfaceAction::Transient
                } else if graph.reuses_gpu_paint_source(id) {
                    DebugSurfaceAction::Reuse
                } else {
                    DebugSurfaceAction::Reraster
                },
                key: (!is_transient).then(|| source.key()),
                desc: source.descriptor(self.max_texture_dimension_2d()),
                scale_factor: self.scale_factor,
            });
        }
        diagnostics
    }

    /// What the last frame did with each target it shows.
    #[cfg(any(test, feature = "renderer-test-support"))]
    pub(crate) fn scene_target_actions_for_test(&self) -> Vec<DebugSurfaceAction> {
        let diagnostics = self.frame.surface_diagnostics.iter();
        diagnostics
            .filter(|it| it.kind != DebugSurfaceKind::GpuSource)
            .map(|it| it.action)
            .collect()
    }
}
