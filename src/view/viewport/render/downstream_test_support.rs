//! Opt-in downstream integration-test observation: controls run their real RSX
//! reconciliation and renderer.
use super::*;
use crate::view::debug::DebugSurfaceAction;
use crate::view::frame_graph::PersistentTextureKey;
mod diagnostics;
pub use diagnostics::RendererTestDiagnostics;

pub(in crate::view::viewport) struct OffscreenRedrawTarget {
    size: [u32; 2],
    dpr: f32,
    texture: Option<wgpu::Texture>,
}

pub struct RendererTestFrame {
    pub diagnostics: Option<RendererTestDiagnostics>,
    /// CPU milliseconds: total, begin, layout, prepare, property sync, build,
    /// compile, execute, finish, end. Offscreen acquisition excludes host present.
    pub cpu_ms: [f64; 10],
    pub command_replays: usize,
    pub texture: wgpu::Texture,
    pub rerasterizations: usize,
    pub reuses: usize,
    pub resident_rasters: usize,
    pub texture_bytes: u64,
    /// Actual offscreen pool texture creations; excludes the harness output texture.
    pub target_allocations: u64,
    pub persistent_targets: Vec<(String, [u32; 2])>,
}

impl Viewport {
    /// Run the normal layout pass after a headless commit with no GPU surface.
    pub fn layout_for_test(&mut self) {
        let _runtime = self.runtime.enter();
        let _ = self.run_layout_pass_with_registered_sync(true);
        // The rest of a real frame that events depend on.
        self.run_node_commands_after_layout();
        let scene = &mut self.scene;
        scene.node_arena.sync_popup_stack(&mut scene.popup_stack);
    }

    /// Demand-driven offscreen target: allocation happens at the first surface pass,
    /// after the production no-change gate and offscreen recording. A skipped redraw returns None.
    pub fn render_rsx_redraw_offscreen_for_test(
        &mut self,
        root: &RsxNode,
        device: wgpu::Device,
        queue: wgpu::Queue,
        size: [u32; 2],
        dpr: f32,
        now: Instant,
    ) -> Result<Option<wgpu::Texture>, String> {
        if !dpr.is_finite() || dpr <= 0. || size.contains(&0) {
            return Err("invalid test viewport".into());
        }
        self.gpu.device = Some(device);
        self.gpu.queue = Some(queue);
        self.set_size(size[0], size[1]);
        self.set_scale_factor(dpr);
        self.update_logical_size(size[0], size[1]);
        self.frame.offscreen_redraw_target = Some(OffscreenRedrawTarget {
            size,
            dpr,
            texture: None,
        });
        let before = self.frame.completion_counts;
        self.render_rsx_at(root, now, None)?;
        let target = self.frame.offscreen_redraw_target.take().unwrap();
        let after = self.frame.completion_counts;
        let frames = u64::from(target.texture.is_some());
        if after.aborts == before.aborts + 1
            && after.acquires == before.acquires + 1
            && after.submits == before.submits
            && frames == 0
            && self.frame.render_required
            && self.frame.frame_state.is_none()
        {
            return Ok(None);
        }
        if after.acquires != before.acquires + frames
            || after.submits != before.submits + frames
            || after.aborts != before.aborts
            || self.frame.frame_state.is_some()
        {
            return Err(format!("unclean demand frame: {before:?} -> {after:?}"));
        }
        Ok(target.texture)
    }

    /// Compile and execute a caller-built frame graph once on an offscreen
    /// target of `size` physical pixels, then submit and return that target.
    /// Passes reach the target by writing the surface. A failed frame is
    /// discarded, not submitted.
    #[doc(hidden)]
    pub fn execute_frame_graph_offscreen_for_test(
        &mut self,
        graph: &mut crate::view::frame_graph::FrameGraph,
        device: wgpu::Device,
        queue: wgpu::Queue,
        size: [u32; 2],
    ) -> Result<wgpu::Texture, String> {
        self.draw_offscreen_for_test(device, queue, size, |viewport| {
            graph.set_surface_desc(viewport.frame_surface_desc());
            let mut scheduled = graph
                .compile_scheduled(viewport)
                .map_err(|error| format!("graph compile failed: {error:?}"))?;
            graph
                .execute_scheduled(viewport, &mut scheduled)
                .map_err(|error| format!("graph execute failed: {error:?}"))
        })
    }

    fn draw_offscreen_for_test(
        &mut self,
        device: wgpu::Device,
        queue: wgpu::Queue,
        size: [u32; 2],
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<wgpu::Texture, String> {
        if size.contains(&0) {
            return Err("invalid test viewport".into());
        }
        self.begin_offscreen_test_frame(
            device,
            queue,
            size[0],
            size[1],
            wgpu::TextureFormat::Rgba8Unorm,
        )?;
        let texture = self
            .frame
            .frame_state
            .as_ref()
            .and_then(|frame| frame.offscreen_texture.clone())
            .ok_or("missing offscreen target")?;
        match draw(self) {
            Ok(()) => {
                let _ = self.submit_and_present_frame();
                Ok(texture)
            }
            Err(error) => {
                self.abort_frame();
                Err(error)
            }
        }
    }

    /// Present offscreen frames as a premultiplied surface receives them, in
    /// place of the straight alpha the readback harness defaults to.
    pub fn present_premultiplied_for_test(&mut self) {
        self.gpu.surface_alpha = SurfaceAlpha::Premultiplied;
    }

    /// Render the next offscreen frame into `texture`, one that an earlier
    /// frame returned and that is no longer needed, if it has the right size.
    /// A window presents from a few textures in turn; a new one every frame
    /// costs more than many frames themselves.
    pub fn return_offscreen_texture_for_test(&mut self, texture: wgpu::Texture) {
        self.frame.returned_offscreen_texture = Some(texture);
    }

    /// Fail the next offscreen surface acquisition at the production pass boundary.
    pub fn fail_next_surface_acquisition_for_test(&mut self) {
        self.frame.fail_next_surface_acquisition = true;
    }

    /// Owners skipped because the last submitted frame lacked paint inputs.
    pub fn omitted_paint_count_for_test(&self) -> usize {
        self.frame.left_out_paint.len()
    }

    pub fn frame_acquisition_count_for_test(&self) -> u64 {
        self.frame.completion_counts.acquires
    }

    pub(super) fn prepare_offscreen_redraw_for_test(&mut self) -> Option<BeginFrameProfile> {
        let target = self.frame.offscreen_redraw_target.as_ref()?;
        let (size, dpr) = (target.size, target.dpr);
        self.prepare_offscreen_test_frame(
            self.gpu.device.clone()?,
            self.gpu.queue.clone()?,
            size[0],
            size[1],
            wgpu::TextureFormat::Rgba8Unorm,
        )
        .ok()?;
        self.pending_size = None;
        self.needs_reconfigure = false;
        self.set_scale_factor(dpr);
        Some(BeginFrameProfile {
            create_encoder_ms: 0.,
        })
    }

    pub(in crate::view::viewport) fn note_offscreen_acquisition(&mut self, texture: wgpu::Texture) {
        if let Some(target) = self.frame.offscreen_redraw_target.as_mut() {
            target.texture = Some(texture);
            self.frame.completion_counts.acquires += 1;
        }
    }

    /// Opt-in fine-grained CPU diagnostics; time these separately from benchmarks.
    pub fn set_renderer_diagnostics_for_test(&mut self, enabled: bool) {
        self.frame.diagnostics_enabled = enabled;
        self.frame.last_diagnostics = None;
    }

    /// Exercise the native entry. Surface acquisition retries remain normal
    /// host behavior and yield no sample.
    #[doc(hidden)]
    pub fn render_frame_for_performance(&mut self) -> RenderFrameResult {
        self.render_frame()
    }
    /// Last production frame's CPU phases and cumulative completion counts.
    /// Completion phases: staging, encoder finish, submit, cleanup, present, wait.
    #[doc(hidden)]
    pub fn renderer_performance_sample(&self) -> ([f64; 10], [f64; 6], (u64, u64, u64)) {
        (
            self.frame.last_cpu_phases,
            self.frame.last_completion_phases,
            self.frame_completion_counts_for_test(),
        )
    }
    /// Acquire an offscreen test target and use the normal RSX frame pipeline.
    /// `now` is one deterministic semantic animation time, not a profiling clock.
    /// Panics/errors fail the test; callers must not continue a failed frame.
    #[doc(hidden)]
    pub fn render_rsx_offscreen_for_test(
        &mut self,
        root: &RsxNode,
        device: wgpu::Device,
        queue: wgpu::Queue,
        size: [u32; 2],
        dpr: f32,
        now: crate::time::Instant,
    ) -> Result<RendererTestFrame, String> {
        if !dpr.is_finite() || dpr <= 0.0 || size.contains(&0) {
            return Err("invalid test viewport".into());
        }
        self.frame.last_diagnostics = None;
        let allocations_before = self
            .frame
            .offscreen_render_target_pool
            .created_texture_count();
        self.begin_offscreen_test_frame(
            device,
            queue,
            size[0],
            size[1],
            wgpu::TextureFormat::Rgba8Unorm,
        )?;
        // Acquisition resets scale; this order is required on every frame.
        self.set_scale_factor(dpr);
        self.clear_color = Box::new(crate::style::Color::rgba(0, 0, 0, 0));
        let texture = self
            .frame
            .frame_state
            .as_ref()
            .unwrap()
            .offscreen_texture
            .clone()
            .unwrap();
        let before = self.frame_completion_counts_for_test();
        self.render_rsx_at(root, now, None)?;
        let after = self.frame_completion_counts_for_test();
        if self.frame.frame_state.is_some() || after != (before.0 + 1, before.1, before.2) {
            return Err(format!(
                "frame did not submit cleanly: {before:?} -> {after:?}"
            ));
        }
        let actions = self.scene_target_actions_for_test();
        let mut resident_rasters = 0;
        let mut texture_bytes = 0;
        let mut persistent_targets = Vec::new();
        for (key, desc) in &self.frame.drawn_persistent_textures {
            // Shadow templates are a shared cache, not surface residency.
            if matches!(key, PersistentTextureKey::ShadowTemplate(_)) {
                continue;
            }
            texture_bytes += crate::view::raster_cost::texture_desc_payload_bytes(desc).bytes;
            if matches!(key, PersistentTextureKey::SceneTarget(_)) {
                if !self.has_compatible_persistent_render_target(*key, desc) {
                    return Err("missing resident color".into());
                }
                resident_rasters += 1;
                persistent_targets.push((format!("{key:?}"), [desc.width(), desc.height()]));
            }
        }
        persistent_targets.sort();
        Ok(RendererTestFrame {
            diagnostics: self.frame.last_diagnostics.take(),
            cpu_ms: self.frame.last_cpu_phases,
            target_allocations: self
                .frame
                .offscreen_render_target_pool
                .created_texture_count()
                - allocations_before,
            command_replays: self.compositor.scene_frames.recorder.stats.replays(),
            texture,
            resident_rasters,
            texture_bytes,
            persistent_targets,
            rerasterizations: actions
                .iter()
                .filter(|action| **action == DebugSurfaceAction::Reraster)
                .count(),
            reuses: actions
                .iter()
                .filter(|action| **action == DebugSurfaceAction::Reuse)
                .count(),
        })
    }
}
