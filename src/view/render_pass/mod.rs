use crate::ui::work_profile::count_render_commands;
use crate::view::frame_graph::{
    ComputePassBuilder, ComputeRecordContext, GraphicsPassBuilder, GraphicsRecordContext,
    PrepareContext, TransferPassBuilder, TransferRecordContext,
};
use crate::view::viewport::Viewport;
use wgpu::util::DeviceExt;

pub(crate) mod backdrop;
mod background_pipeline;
pub(crate) mod blur_module;
pub(crate) mod buffer_bindings;
pub(crate) mod clear_pass;
pub(crate) mod composite_layer_pass;
pub(crate) mod debug_overlay_pass;
pub(crate) mod draw_rect_pass;
pub(crate) mod present_surface_pass;
pub(crate) mod rect_batch;
mod rect_shader;
pub(crate) mod render_target;
mod shader_source;
pub(crate) mod shadow_module;
pub(crate) mod text_pass;
pub(crate) mod texture_composite_pass;
pub(crate) use clear_pass::ClearPass;
#[cfg(test)]
pub(crate) use draw_rect_pass::DrawRectPass;
pub(crate) use draw_rect_pass::RectRenderMode;
pub use render_target::TextureRef;
pub(crate) use shadow_module::{ShadowCaster, ShadowInset, ShadowParams, ShadowShape};
#[cfg(any(test, feature = "renderer-test-support"))]
#[doc(hidden)]
pub use text_pass::clear_text_resources_cache;
#[cfg(test)]
pub(crate) use texture_composite_pass::{TextureCompositeInput, TextureCompositePass};

/// The pipelines for targets of `format`, of everything that draws into the
/// targets of a scene. Requests those that are not there yet.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn prepare_format(
    scope: u64,
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
) -> Vec<background_pipeline::BackgroundPipeline> {
    let mut requested = Vec::new();
    draw_rect_pass::prepare_format(scope, device, format, &mut requested);
    text_pass::prepare_format(scope, device, format, &mut requested);
    texture_composite_pass::prepare_format(scope, device, format, &mut requested);
    composite_layer_pass::prepare_format(scope, device, format, &mut requested);
    requested
}

pub(crate) fn release_scoped_resources(scope: u64) {
    backdrop::release_scope(scope);
    draw_rect_pass::release_scope(scope);
    shadow_module::release_scope(scope);
    blur_module::release_scope(scope);
    composite_layer_pass::release_scope(scope);
    debug_overlay_pass::release_scope(scope);
    present_surface_pass::release_scope(scope);
    text_pass::release_scope(scope);
}

/// Recording access to one wgpu render pass for one logical graphics pass.
///
/// Draw-rect passes queue instances into a pending instanced draw shared by
/// the whole render pass. Every other method that records a command flushes
/// that pending draw first, so command order matches logical pass order.
pub struct GraphicsCtx<'a, 'ctx, 'res, 'pass> {
    frame_resources: &'a mut GraphicsRecordContext<'ctx, 'res>,
    render_pass: &'a mut wgpu::RenderPass<'pass>,
    buffer_bindings: &'a mut buffer_bindings::GraphicsBufferBindings,
    rect_batch: &'a mut rect_batch::RectDrawBatch,
}

impl<'a, 'ctx, 'res, 'pass> GraphicsCtx<'a, 'ctx, 'res, 'pass> {
    pub(crate) fn new(
        frame_resources: &'a mut GraphicsRecordContext<'ctx, 'res>,
        render_pass: &'a mut wgpu::RenderPass<'pass>,
        buffer_bindings: &'a mut buffer_bindings::GraphicsBufferBindings,
        rect_batch: &'a mut rect_batch::RectDrawBatch,
    ) -> Self {
        Self {
            frame_resources,
            render_pass,
            buffer_bindings,
            rect_batch,
        }
    }

    fn flush_rect_batch(&mut self) {
        self.rect_batch.flush(self.render_pass);
    }

    /// Binds every buffer again, whatever is bound now.
    pub(crate) fn forget_buffer_bindings(&mut self) {
        *self.buffer_bindings = buffer_bindings::GraphicsBufferBindings::default();
    }

    /// Adds one prepared rectangle to the pending instanced draw, starting a
    /// new run when it cannot extend the current one. Returns false when the
    /// frame's instance storage cannot be bound.
    #[cfg(test)]
    pub(crate) fn draw_rect_instances(
        &mut self,
        prepared: &draw_rect_pass::PreparedRectPipeline,
        draw: &draw_rect_pass::PreparedRectDraw,
    ) -> bool {
        // Waits here, on first use, for a pipeline still building.
        self.queue_rect_instances(prepared.pipeline.get(), prepared, draw)
    }

    /// Like [`Self::draw_rect_instance`], but also returns false when the
    /// pipeline could not be built.
    pub(crate) fn try_draw_rect_instances(
        &mut self,
        prepared: &draw_rect_pass::PreparedRectPipeline,
        draw: &draw_rect_pass::PreparedRectDraw,
    ) -> bool {
        prepared
            .pipeline
            .try_get()
            .is_some_and(|pipeline| self.queue_rect_instances(pipeline, prepared, draw))
    }

    fn queue_rect_instances(
        &mut self,
        pipeline: &wgpu::RenderPipeline,
        prepared: &draw_rect_pass::PreparedRectPipeline,
        draw: &draw_rect_pass::PreparedRectDraw,
    ) -> bool {
        if self.rect_batch.try_extend(
            pipeline,
            draw.scissor,
            draw.stencil_reference,
            draw.instances.clone(),
        ) {
            return true;
        }
        self.flush_rect_batch();
        // Resolved at record time: a later flush in the same frame may have
        // replaced the instance or gradient buffer since this rect prepared.
        let Some(bind_group) = self.frame_resources.viewport().rect_bind_group(
            prepared.layout_key,
            &prepared.bind_group_layout,
            prepared.uses_gradient_stops,
        ) else {
            return false;
        };
        self.rect_batch.start(
            pipeline.clone(),
            bind_group,
            draw.scissor,
            draw.stencil_reference,
            draw.instances.clone(),
        );
        true
    }

    pub fn frame_resources(&mut self) -> &mut GraphicsRecordContext<'ctx, 'res> {
        self.frame_resources
    }

    pub fn viewport(&mut self) -> &mut Viewport {
        self.frame_resources.viewport()
    }

    pub fn mark_execution_failed(&mut self) {
        self.frame_resources.mark_execution_failed();
    }

    pub fn set_pipeline(&mut self, pipeline: &wgpu::RenderPipeline) {
        self.flush_rect_batch();
        self.render_pass.set_pipeline(pipeline);
        count_render_commands(1, 0);
    }

    pub fn set_bind_group(
        &mut self,
        index: u32,
        bind_group: &wgpu::BindGroup,
        offsets: &[wgpu::DynamicOffset],
    ) {
        self.flush_rect_batch();
        self.render_pass.set_bind_group(index, bind_group, offsets);
        count_render_commands(1, 0);
    }

    pub fn set_vertex_buffer(&mut self, slot: u32, buffer_slice: wgpu::BufferSlice<'_>) {
        self.flush_rect_batch();
        self.buffer_bindings
            .set_vertex_buffer(self.render_pass, slot, buffer_slice);
    }

    pub fn set_index_buffer(
        &mut self,
        buffer_slice: wgpu::BufferSlice<'_>,
        index_format: wgpu::IndexFormat,
    ) {
        self.flush_rect_batch();
        self.buffer_bindings
            .set_index_buffer(self.render_pass, buffer_slice, index_format);
    }

    pub fn set_scissor_rect(&mut self, x: u32, y: u32, width: u32, height: u32) {
        self.flush_rect_batch();
        self.render_pass.set_scissor_rect(x, y, width, height);
        count_render_commands(1, 0);
    }

    pub fn set_stencil_reference(&mut self, reference: u32) {
        self.flush_rect_batch();
        self.render_pass.set_stencil_reference(reference);
        count_render_commands(1, 0);
    }

    pub fn draw(&mut self, vertices: std::ops::Range<u32>, instances: std::ops::Range<u32>) {
        self.flush_rect_batch();
        self.render_pass.draw(vertices, instances);
        count_render_commands(0, 1);
    }

    pub fn draw_indexed(
        &mut self,
        indices: std::ops::Range<u32>,
        base_vertex: i32,
        instances: std::ops::Range<u32>,
    ) {
        self.flush_rect_batch();
        self.render_pass
            .draw_indexed(indices, base_vertex, instances);
        count_render_commands(0, 1);
    }
}

pub struct ComputeCtx<'a, 'ctx, 'res, 'pass> {
    frame_resources: &'a mut ComputeRecordContext<'ctx, 'res>,
    scope: BackendComputeScope<'a, 'pass>,
}

impl<'a, 'ctx, 'res, 'pass> ComputeCtx<'a, 'ctx, 'res, 'pass> {
    pub(crate) fn from_compute_pass(
        frame_resources: &'a mut ComputeRecordContext<'ctx, 'res>,
        compute_pass: &'a mut wgpu::ComputePass<'pass>,
    ) -> Self {
        Self {
            frame_resources,
            scope: BackendComputeScope::Compute(compute_pass),
        }
    }

    pub fn frame_resources(&mut self) -> &mut ComputeRecordContext<'ctx, 'res> {
        self.frame_resources
    }

    pub fn viewport(&mut self) -> &mut Viewport {
        self.frame_resources.viewport()
    }

    #[allow(dead_code, reason = "no pass of this crate needs it yet")]
    pub(crate) fn raw_compute_pass(&mut self) -> Option<&mut wgpu::ComputePass<'pass>> {
        match &mut self.scope {
            BackendComputeScope::Compute(pass) => Some(*pass),
        }
    }
}

pub struct TransferCtx<'a, 'ctx, 'res> {
    frame_resources: &'a mut TransferRecordContext<'ctx, 'res>,
    encoder: &'a mut wgpu::CommandEncoder,
}

impl<'a, 'ctx, 'res> TransferCtx<'a, 'ctx, 'res> {
    pub(crate) fn new(
        frame_resources: &'a mut TransferRecordContext<'ctx, 'res>,
        encoder: &'a mut wgpu::CommandEncoder,
    ) -> Self {
        Self {
            frame_resources,
            encoder,
        }
    }

    pub fn frame_resources(&mut self) -> &mut TransferRecordContext<'ctx, 'res> {
        self.frame_resources
    }

    pub fn viewport(&mut self) -> &mut Viewport {
        self.frame_resources.viewport()
    }

    #[allow(dead_code, reason = "no pass of this crate needs it yet")]
    pub(crate) fn command_encoder(&mut self) -> &mut wgpu::CommandEncoder {
        self.encoder
    }
}

pub trait GraphicsPass {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>);
    fn prepare(&mut self, _ctx: &mut PrepareContext<'_, '_>) {}
    fn execute(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>);
    fn name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
}

pub trait ComputePass {
    fn setup(&mut self, builder: &mut ComputePassBuilder<'_, '_>);
    fn prepare(&mut self, _ctx: &mut PrepareContext<'_, '_>) {}
    fn execute(&mut self, ctx: &mut ComputeCtx<'_, '_, '_, '_>);
}

pub trait TransferPass {
    fn setup(&mut self, builder: &mut TransferPassBuilder<'_, '_>);
    fn prepare(&mut self, _ctx: &mut PrepareContext<'_, '_>) {}
    fn execute(&mut self, ctx: &mut TransferCtx<'_, '_, '_>);
}

pub(crate) trait PassNodeDyn {
    fn setup(&mut self, builder: &mut crate::view::frame_graph::PassBuilderState<'_>);
    fn prepare(&mut self, ctx: &mut PrepareContext<'_, '_>);
    fn execute_graphics(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>);
    fn execute_compute(&mut self, ctx: &mut ComputeCtx<'_, '_, '_, '_>);
    fn execute_transfer(&mut self, ctx: &mut TransferCtx<'_, '_, '_>);
    fn name(&self) -> &'static str;
    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any;
    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

enum BackendComputeScope<'a, 'pass> {
    Compute(&'a mut wgpu::ComputePass<'pass>),
}

// ---------------------------------------------------------------------------
// Transient buffer tracking (WebGPU / wasm32)
//
// On WebGPU, GPU buffer destruction relies on JS garbage collection, which
// does not know about GPU memory pressure.  Per-frame `create_buffer_init`
// calls therefore leak until GC decides to run — which in Firefox can mean
// tens of GB of GPU memory growth.
//
// We collect all per-frame ("transient") buffers in a thread-local Vec and
// explicitly call `buffer.destroy()` after the frame encoder is either
// submitted or discarded.
// Destroying a buffer that is in use by already-submitted GPU work is valid
// per the WebGPU specification.
// ---------------------------------------------------------------------------

#[cfg(target_arch = "wasm32")]
std::thread_local! {
    static FRAME_TRANSIENT_BUFFERS: std::cell::RefCell<Vec<wgpu::Buffer>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Create a GPU buffer via `create_buffer_init`, and on wasm32 register it
/// for explicit destruction after the current frame's encoder is submitted
/// or discarded.
///
/// Use this for buffers that live only until the end of the current frame
/// (vertex/index/uniform buffers created inside render-pass `execute`).
/// Do **not** use this for buffers that are cached across frames.
pub(crate) fn create_transient_buffer(
    device: &wgpu::Device,
    desc: &wgpu::util::BufferInitDescriptor<'_>,
) -> wgpu::Buffer {
    let buffer = device.create_buffer_init(desc);
    #[cfg(target_arch = "wasm32")]
    FRAME_TRANSIENT_BUFFERS.with(|v| v.borrow_mut().push(buffer.clone()));
    buffer
}

/// Destroy all transient buffers that were created during the current frame.
/// Call once after `queue.submit()` or after dropping an unsubmitted encoder.
#[cfg(target_arch = "wasm32")]
pub(crate) fn destroy_frame_transient_buffers() {
    FRAME_TRANSIENT_BUFFERS.with(|v| {
        for buffer in v.borrow_mut().drain(..) {
            buffer.destroy();
        }
    });
}

pub(crate) struct GraphicsPassWrapper<P: GraphicsPass> {
    pub pass: P,
}

impl<P: GraphicsPass + 'static> PassNodeDyn for GraphicsPassWrapper<P> {
    fn setup(&mut self, builder: &mut crate::view::frame_graph::PassBuilderState<'_>) {
        let mut builder = GraphicsPassBuilder::new(builder);
        self.pass.setup(&mut builder);
    }

    fn prepare(&mut self, ctx: &mut PrepareContext<'_, '_>) {
        self.pass.prepare(ctx);
    }

    fn execute_graphics(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        self.pass.execute(ctx);
    }

    fn execute_compute(&mut self, _ctx: &mut ComputeCtx<'_, '_, '_, '_>) {
        unreachable!("graphics pass encoded through compute path");
    }

    fn execute_transfer(&mut self, _ctx: &mut TransferCtx<'_, '_, '_>) {
        unreachable!("graphics pass encoded through transfer path");
    }

    fn name(&self) -> &'static str {
        self.pass.name()
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub(crate) struct ComputePassWrapper<P: ComputePass> {
    pub pass: P,
}

impl<P: ComputePass + 'static> PassNodeDyn for ComputePassWrapper<P> {
    fn setup(&mut self, builder: &mut crate::view::frame_graph::PassBuilderState<'_>) {
        let mut builder = ComputePassBuilder::new(builder);
        self.pass.setup(&mut builder);
    }

    fn prepare(&mut self, ctx: &mut PrepareContext<'_, '_>) {
        self.pass.prepare(ctx);
    }

    fn execute_graphics(&mut self, _ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        unreachable!("compute pass encoded through graphics path");
    }

    fn execute_compute(&mut self, ctx: &mut ComputeCtx<'_, '_, '_, '_>) {
        self.pass.execute(ctx);
    }

    fn execute_transfer(&mut self, _ctx: &mut TransferCtx<'_, '_, '_>) {
        unreachable!("compute pass encoded through transfer path");
    }

    fn name(&self) -> &'static str {
        std::any::type_name::<P>()
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub(crate) struct TransferPassWrapper<P: TransferPass> {
    pub pass: P,
}

impl<P: TransferPass + 'static> PassNodeDyn for TransferPassWrapper<P> {
    fn setup(&mut self, builder: &mut crate::view::frame_graph::PassBuilderState<'_>) {
        let mut builder = TransferPassBuilder::new(builder);
        self.pass.setup(&mut builder);
    }

    fn prepare(&mut self, ctx: &mut PrepareContext<'_, '_>) {
        self.pass.prepare(ctx);
    }

    fn execute_graphics(&mut self, _ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        unreachable!("transfer pass encoded through graphics path");
    }

    fn execute_compute(&mut self, _ctx: &mut ComputeCtx<'_, '_, '_, '_>) {
        unreachable!("transfer pass encoded through compute path");
    }

    fn execute_transfer(&mut self, ctx: &mut TransferCtx<'_, '_, '_>) {
        self.pass.execute(ctx);
    }

    fn name(&self) -> &'static str {
        std::any::type_name::<P>()
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
