//! Instanced rectangle runs within one wgpu render pass.
//!
//! Each draw contributes instances of the frame's instance array.
//! Consecutive draws whose instances are contiguous
//! and share pipeline, scissor and stencil reference extend one pending run;
//! the run is recorded as a single instanced draw before any other command
//! reaches the render pass, and when the render pass ends. A single draw
//! rasterizes and blends its instances in order, so ordering semantics
//! (alpha blending, stencil increment/decrement) are unchanged.
//!
//! Like `GraphicsBufferBindings`, this state never survives a render pass.

use std::ops::Range;

struct PendingRectRun {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    scissor: [u32; 4],
    stencil_reference: Option<u32>,
    instances: Range<u32>,
}

#[derive(Default)]
pub(crate) struct RectDrawBatch {
    pending: Option<PendingRectRun>,
}

impl RectDrawBatch {
    /// Appends `instances` to the pending run when they continue that run with
    /// identical recording state.
    pub(crate) fn try_extend(
        &mut self,
        pipeline: &wgpu::RenderPipeline,
        scissor: [u32; 4],
        stencil_reference: Option<u32>,
        instances: Range<u32>,
    ) -> bool {
        let Some(run) = self.pending.as_mut() else {
            return false;
        };
        let continues = run.instances.end == instances.start
            && run.scissor == scissor
            && run.stencil_reference == stencil_reference
            && run.pipeline == *pipeline;
        if continues {
            run.instances.end = instances.end;
        }
        continues
    }

    /// Starts a new run. Any pending run must have been flushed first.
    pub(crate) fn start(
        &mut self,
        pipeline: wgpu::RenderPipeline,
        bind_group: wgpu::BindGroup,
        scissor: [u32; 4],
        stencil_reference: Option<u32>,
        instances: Range<u32>,
    ) {
        debug_assert!(self.pending.is_none(), "flush before starting a rect run");
        self.pending = Some(PendingRectRun {
            pipeline,
            bind_group,
            scissor,
            stencil_reference,
            instances,
        });
    }

    /// Records the pending run, if any, as one instanced draw.
    pub(crate) fn flush(&mut self, pass: &mut wgpu::RenderPass<'_>) {
        let Some(run) = self.pending.take() else {
            return;
        };
        pass.set_pipeline(&run.pipeline);
        pass.set_bind_group(0, &run.bind_group, &[]);
        if let Some(reference) = run.stencil_reference {
            pass.set_stencil_reference(reference);
        }
        let [x, y, width, height] = run.scissor;
        pass.set_scissor_rect(x, y, width, height);
        // The shader emits the six quad corners procedurally per instance.
        let count = run.instances.len();
        pass.draw(0..6, run.instances);
        let state_changes = 3 + usize::from(run.stencil_reference.is_some());
        crate::ui::work_profile::count_render_commands(state_changes, 1);
        crate::ui::work_profile::count(|p| {
            p.rect_draw_calls += 1;
            p.rect_instances += count;
        });
    }
}
