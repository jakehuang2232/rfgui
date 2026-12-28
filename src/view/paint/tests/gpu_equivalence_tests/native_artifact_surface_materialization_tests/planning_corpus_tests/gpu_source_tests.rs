use super::super::style_pipeline_tests::read_submitted_texture;
use super::*;
use crate::view::base_component::{
    BoxModelSnapshot, DirtyFlags, ElementTrait, EventTarget, LayoutConstraints, LayoutPlacement,
    Layoutable, PaintResourcePreparationContext,
};
use crate::view::gpu_paint::{GpuPaintPlan, GpuPaintProgram, GpuPaintSource, GpuPaintSourceId};
use std::sync::Arc;
mod deferred_tests;
mod inline_atomic_tests;
mod lifecycle_tests;
mod mixed_changes_tests;
mod oversized_tests;
mod passes_tests;
mod scene_tests;
mod vertex_growth_tests;

const SHADER: &str = r#"
struct Uniform { color: vec4<f32> }
@group(0) @binding(0) var<uniform> u: Uniform;
@vertex fn vs_main(@location(0) p: vec2<f32>) -> @builtin(position) vec4<f32> { return vec4(p,0.,1.); }
@fragment fn fs_main() -> @location(0) vec4<f32> { return u.color; }
"#;
fn program() -> Arc<GpuPaintProgram> {
    static P: std::sync::OnceLock<Arc<GpuPaintProgram>> = std::sync::OnceLock::new();
    P.get_or_init(|| {
        GpuPaintProgram::new(
            SHADER.into(),
            8,
            wgpu::VertexStepMode::Vertex,
            Arc::from([wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 0,
                shader_location: 0,
            }]),
        )
        .unwrap()
    })
    .clone()
}
fn source(
    id: GpuPaintSourceId,
    revision: u64,
    size: [f32; 2],
    dpr: f32,
    color: [f32; 4],
    triangles: usize,
) -> GpuPaintSource {
    let quad: [f32; 12] = [-1., -1., 1., -1., -1., 1., -1., 1., 1., -1., 1., 1.];
    let vertices = quad
        .into_iter()
        .cycle()
        .take(triangles * 6)
        .collect::<Vec<_>>();
    GpuPaintSource::new(
        id,
        revision,
        size.map(|n| (n * dpr).ceil() as u32),
        dpr,
        program(),
        Arc::from(bytemuck::cast_slice(&color)),
        Arc::from(bytemuck::cast_slice(&vertices)),
        (triangles * 3) as u32,
        1,
    )
    .unwrap()
}
struct GpuHost {
    id: u64,
    source_id: GpuPaintSourceId,
    position: [f32; 2],
    size: [f32; 2],
    revision: u64,
    color: [f32; 4],
    visible: bool,
    source: Option<GpuPaintSource>,
    dirty: DirtyFlags,
    triangles: usize,
    deferred: bool,
    /// Draw the source instead of a call in `color`.
    passes: Option<passes_tests::Sum>,
}
impl GpuHost {
    fn new(id: u64) -> Self {
        Self {
            id,
            source_id: GpuPaintSourceId::new(),
            position: [0.; 2],
            size: [20., 16.],
            revision: 1,
            color: [1., 0., 0., 1.],
            visible: true,
            source: None,
            dirty: DirtyFlags::ALL,
            triangles: 2,
            deferred: false,
            passes: None,
        }
    }
}
impl Layoutable for GpuHost {
    fn requires_paint_resource_preparation(&self) -> bool {
        true
    }
    fn prepare_paint_resources(&mut self, c: PaintResourcePreparationContext) {
        self.source = self.visible.then(|| {
            if let Some(passes) = &self.passes {
                let extent = self.size.map(|n| (n * c.device_scale).ceil() as u32);
                return GpuPaintSource::from_passes(
                    self.source_id,
                    self.revision,
                    extent,
                    c.device_scale,
                    passes.clone(),
                )
                .unwrap();
            }
            source(
                self.source_id,
                self.revision,
                self.size,
                c.device_scale,
                self.color,
                self.triangles,
            )
        });
    }
    fn measure(&mut self, _: LayoutConstraints, _: &mut NodeArena) {}
    fn place(&mut self, p: LayoutPlacement, _: &mut NodeArena) {
        self.position = [p.parent_x, p.parent_y];
    }
    fn measured_size(&self) -> (f32, f32) {
        (self.size[0], self.size[1])
    }
    fn set_layout_width(&mut self, n: f32) {
        self.size[0] = n;
    }
    fn set_layout_height(&mut self, n: f32) {
        self.size[1] = n;
    }
}
impl EventTarget for GpuHost {}
impl ElementTrait for GpuHost {
    fn stable_id(&self) -> u64 {
        self.id
    }
    fn box_model_snapshot(&self) -> BoxModelSnapshot {
        BoxModelSnapshot {
            node_id: self.id,
            parent_id: None,
            x: self.position[0],
            y: self.position[1],
            width: self.size[0],
            height: self.size[1],
            border_radius: 0.,
            should_render: self.visible,
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn prepared_gpu_paint_source(&self) -> Option<&GpuPaintSource> {
        self.source.as_ref()
    }
    fn retained_paint_signature(&self) -> u64 {
        self.revision
    }
    fn retained_paint_signature_is_complete(&self) -> bool {
        true
    }
    fn local_dirty_flags(&self) -> DirtyFlags {
        self.dirty
    }
    fn is_deferred_to_root_viewport_render(&self) -> bool {
        self.deferred
    }
    fn clear_local_dirty_flags(&mut self, f: DirtyFlags) {
        self.dirty = self.dirty.without(f);
    }
}
fn scene() -> (NodeArena, NodeKey, NodeKey, NodeKey) {
    let mut a = NodeArena::new();
    let root = commit_element(
        &mut a,
        Box::new(element(0x6e00, [80., 64.], style([80., 64.], None, None))),
    );
    let mut gpu_style = style([20., 16.], Some([4., 8.]), None);
    gpu_style.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
    let group = commit_child(
        &mut a,
        root,
        Box::new(element(0x6e01, [20., 16.], gpu_style)),
    );
    let host = commit_child(&mut a, group, Box::new(GpuHost::new(0x6e02)));
    let mut native_style = style([16., 16.], Some([40., 8.]), Some(BLUE));
    native_style.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
    let native = commit_child(
        &mut a,
        root,
        Box::new(element(0x6e03, [16., 16.], native_style)),
    );
    // Keep the independent native raster under group opacity. Leave its
    // content-change probe at (44, 12) outside the overlap.
    commit_child(
        &mut a,
        native,
        Box::new(element(
            0x6e0f,
            [4., 4.],
            style([4., 4.], Some([8., 8.]), Some(BLUE)),
        )),
    );
    (a, root, host, native)
}
#[test]
fn a_gpu_source_records_once_and_is_drawn_past_the_budget() {
    let (mut arena, root, host, _) = scene();
    let mut viewport = Viewport::new();
    crate::view::viewport::layout_artifact_style_scene_for_test(
        &mut viewport,
        &mut arena,
        root,
        [80., 64.],
    );
    arena.prepare_registered_paint_resources(PaintResourcePreparationContext {
        frame_number: 1,
        device_scale: 1.,
        now: crate::time::Instant::now(),
    });
    let (properties, generations) = sync_identity(&arena, &[root]);
    let artifact = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
    assert_eq!(
        artifact.chunks.iter().filter(|c| c.owner == host).count(),
        1
    );
    let chunk = artifact.chunks.iter().find(|c| c.owner == host).unwrap();
    let ctx = crate::view::paint::PaintRecordingContext::default();
    let owner = arena.get(host).unwrap();
    assert!(
        owner
            .element
            .record_shadow_paint_metadata(
                host,
                chunk.properties,
                chunk.content_revision,
                &arena,
                &ctx
            )
            .is_some()
    );
    drop(owner);
    let used = || {
        artifact.ops.iter().filter_map(|op| match op {
            PaintOp::PreparedGpu(op) => Some(&op.source),
            _ => None,
        })
    };
    // A source past the cache budget is still drawn, without being kept.
    for (fits, transient) in [(true, 0), (false, 1)] {
        let plan = GpuPaintPlan::new(used(), 8192, |_| fits);
        assert_eq!((plan.sources.len(), plan.transient.len()), (1, transient));
    }
}
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_gpu_source_updates_preserve_independent_native_raster() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().unwrap();
    for dpr in [1_u32, 2] {
        let (arena, root, host, _) = scene();
        let mut v = Viewport::new();
        v.install_single_viewport_scene_for_test(arena, root);
        for frame in 0..4 {
            if frame == 2 {
                let mut h = v.node_arena().get_mut(host).unwrap();
                let h = h.element.as_any_mut().downcast_mut::<GpuHost>().unwrap();
                h.color = [0., 1., 0., 1.];
                h.revision += 1;
                h.dirty = DirtyFlags::PAINT;
            }
            v.begin_offscreen_test_frame(
                gpu.device.clone(),
                gpu.queue.clone(),
                80 * dpr,
                64 * dpr,
                FORMAT,
            )?;
            v.set_scale_factor(dpr as f32);
            let observed = v.render_single_viewport_scene_for_test()?;
            let pixels = read_submitted_texture(&observed.texture, gpu, [80 * dpr, 64 * dpr])?;
            for ([x, y], expected) in [
                (
                    [8, 12],
                    if frame < 2 {
                        [255, 0, 0, 128]
                    } else {
                        [0, 255, 0, 128]
                    },
                ),
                ([44, 12], [0, 0, 255, 128]),
                ([28, 12], [0; 4]),
            ] {
                let at = ((y * dpr * 80 * dpr + x * dpr) * 4) as usize;
                assert!(
                    pixels[at..at + 4]
                        .iter()
                        .zip(expected)
                        .all(|(a, b)| a.abs_diff(b) <= 1),
                    "DPR={dpr} frame={frame} ({x},{y}) {:?} expected {expected:?}",
                    &pixels[at..at + 4]
                );
            }
            assert_eq!(observed.actions.len(), 2);
            if frame % 2 == 1 {
                assert!(
                    observed
                        .actions
                        .iter()
                        .all(|a| *a == DebugSurfaceAction::Reuse)
                );
            }
            if frame == 2 {
                assert_eq!(
                    observed
                        .actions
                        .iter()
                        .filter(|a| **a == DebugSurfaceAction::Reuse)
                        .count(),
                    1
                );
            }
        }
    }
    Ok(())
}
