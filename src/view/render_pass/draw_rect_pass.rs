use crate::style::GradientRepeat;
use crate::view::frame_graph::PrepareContext;
use crate::view::frame_graph::slot::{InSlot, OutSlot};
#[cfg(test)]
use crate::view::frame_graph::texture_resource::TextureHandle;
use crate::view::frame_graph::texture_resource::TextureResource;
#[cfg(test)]
use crate::view::frame_graph::{
    GraphicsColorAttachmentOps, GraphicsPassBuilder, GraphicsPassMergePolicy,
};
use crate::view::render_pass::background_pipeline::BackgroundPipeline;
use crate::view::render_pass::render_target::{
    DrawTarget, GraphicsPassContext as RenderPassContext,
    resolve_graphics_pass_scissor_to_target_physical,
};
#[cfg(test)]
use crate::view::render_pass::{GraphicsCtx, GraphicsPass};
use crate::view::viewport::RectTargetId;
use rustc_hash::FxHashSet;
use std::cell::Cell;
use std::num::NonZeroU64;
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GradientKindGpu {
    #[default]
    Linear,
    Radial,
    Conic,
}

/// Packed gradient stop layout matching the WGSL storage buffer element.
/// 32 bytes stride: `color: vec4<f32>`, `pos: vec4<f32>` (.x is position).
#[derive(Default, Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable, PartialEq)]
#[repr(C)]
pub struct GradientStopGpu {
    pub color: [f32; 4],
    pub pos: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct GradientPaint {
    pub kind: GradientKindGpu,
    /// Linear: [p0.x, p0.y, p1.x, p1.y] in local paint-box pixels (pre-scale).
    /// Radial: [cx, cy, rx, ry].
    /// Conic:  [cx, cy, from_angle_rad, 0].
    pub axis: [f32; 4],
    pub repeat: GradientRepeat,
    pub stops: std::sync::Arc<[GradientStopGpu]>,
}

impl Default for GradientPaint {
    fn default() -> Self {
        Self {
            kind: GradientKindGpu::Linear,
            axis: [0.0; 4],
            repeat: GradientRepeat::Once,
            stops: std::sync::Arc::from(Vec::<GradientStopGpu>::new()),
        }
    }
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct RectPassParams {
    pub position: [f32; 2],
    pub size: [f32; 2],
    pub fill_color: [f32; 4],
    pub opacity: f32,
    pub border_widths: [f32; 4],
    pub border_radii: [[f32; 2]; 4],
    pub border_color: [f32; 4],
    pub border_side_colors: [[f32; 4]; 4],
    pub use_border_side_colors: bool,
    pub depth: f32,
    pub gradient: Option<GradientPaint>,
    pub border_gradient: Option<GradientPaint>,
}

impl RectPassParams {
    /// Whether it draws a color that sRGB does not have.
    pub(crate) fn exceeds_srgb(&self) -> bool {
        let side_colors =
            &self.border_side_colors[..if self.use_border_side_colors { 4 } else { 0 }];
        let gradients = [&self.gradient, &self.border_gradient];
        let stops = (gradients.into_iter().flatten()).flat_map(|gradient| gradient.stops.iter());
        [self.fill_color, self.border_color]
            .into_iter()
            .chain(side_colors.iter().copied())
            .chain(stops.map(|stop| stop.color))
            .any(crate::style::color::exceeds_srgb)
    }

    pub fn set_border_side_colors(
        &mut self,
        left: [f32; 4],
        right: [f32; 4],
        top: [f32; 4],
        bottom: [f32; 4],
    ) {
        self.border_side_colors = [left, right, top, bottom];
        self.use_border_side_colors = true;
    }

    pub fn set_border_width(&mut self, width: f32) {
        self.border_widths = [width.max(0.0); 4];
    }

    pub fn set_border_widths(&mut self, left: f32, right: f32, top: f32, bottom: f32) {
        self.border_widths = [left.max(0.0), right.max(0.0), top.max(0.0), bottom.max(0.0)];
    }

    pub fn set_border_radius(&mut self, radius: f32) {
        let r = radius.max(0.0);
        self.border_radii = [[r, r]; 4];
    }

    pub fn set_border_radii(&mut self, radii: [f32; 4]) {
        self.border_radii = radii.map(|v| {
            let r = v.max(0.0);
            [r, r]
        });
    }
}

/// One rectangle as an emitter describes it. It reaches the frame graph
/// through [`FrameGraph::add_draw_rect_pass`], which appends it to a
/// [`RectRunPass`].
///
/// [`FrameGraph::add_draw_rect_pass`]: crate::view::frame_graph::FrameGraph::add_draw_rect_pass
pub struct DrawRectPass {
    params: RectPassParams,
    scissor_rect: Option<[u32; 4]>,
    stencil_mode: RectStencilMode,
    color_write_enabled: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    clear_target: bool,
    render_mode: RectRenderMode,
    /// Set for an opaque rectangle: its place in the depth order.
    opaque_depth_order: Option<u32>,
    input: DrawRectInput,
    #[cfg_attr(not(test), allow(dead_code))]
    output: DrawRectOutput,
}

/// Consecutive rectangles drawn into one target, as one logical pass.
///
/// A run declares its attachments once and resolves its target once per
/// frame; each rectangle keeps its own instance, pipeline, scissor and
/// stencil reference, recorded in order exactly as separate passes would be.
/// A run only grows while nothing else was added to the graph, so the
/// rectangles it holds were adjacent in the same render pass anyway.
#[cfg(test)]
pub struct RectRunPass {
    rects: Vec<RunRect>,
    clear_target: bool,
    uses_depth_stencil: bool,
    input: RenderTargetIn,
    output: RenderTargetOut,
    /// Pipelines the run's rectangles use, resolved by `prepare`.
    pipelines: Vec<PreparedRectPipeline>,
    /// One entry per rectangle, resolved by `prepare`; `None` when it could
    /// not be prepared.
    prepared: Vec<Option<PreparedRect>>,
}

/// One rectangle of a run: everything that may differ between rectangles
/// drawn into the same target.
pub(crate) struct RunRect {
    pub(crate) params: RectPassParams,
    pub(crate) scissor_rect: Option<[u32; 4]>,
    pub(crate) pass_context: RenderPassContext,
    /// Setup turns `Disabled` into the stencil test of the clip the
    /// rectangle was emitted in.
    pub(crate) stencil_mode: RectStencilMode,
    pub(crate) color_write_enabled: bool,
    pub(crate) render_mode: RectRenderMode,
    pub(crate) opaque_depth_order: Option<u32>,
    /// Follows from the rest, once asked for.
    pipeline_state: std::cell::OnceCell<RectPipelineState>,
    /// Where it was drawn from last, unless it has to be staged anew anyway.
    staged: Cell<Option<StagedRect>>,
}

/// An instance in the viewport's array, and what it was made for.
#[derive(Clone, Copy)]
struct StagedRect {
    /// Of the array.
    epoch: u32,
    target: RectTargetId,
    instance: u32,
    scissor: [u32; 4],
}

/// The shader and fixed-function state one rectangle draws with.
#[derive(Clone, Copy)]
struct RectPipelineState {
    variant: RectShaderVariant,
    stencil_class: RectStencilClass,
    stencil_reference: Option<u8>,
    shape: RectShaderShape,
    layout_key: u64,
}

/// Outcome of preparing one rectangle for the current frame.
pub(crate) enum PreparedRect {
    /// Degenerate geometry: nothing is drawn.
    Empty,
    Draw(PreparedRectDraw),
}

/// A pipeline and the layout used to bind this frame's instance storage,
/// shared by every rectangle of a run that uses it.
pub(crate) struct PreparedRectPipeline {
    /// May still be building; execute waits for it on first use.
    pub(crate) pipeline: BackgroundPipeline,
    pub(crate) bind_group_layout: wgpu::BindGroupLayout,
    pub(crate) layout_key: u64,
    pub(crate) uses_gradient_stops: bool,
}

/// What recording rectangles needs beyond their pipeline: the dynamic state
/// and where they are in the frame's instance array.
pub(crate) struct PreparedRectDraw {
    /// Index into the run's prepared pipelines.
    pub(crate) pipeline: usize,
    pub(crate) stencil_reference: Option<u32>,
    /// Target-physical scissor `[x, y, width, height]`.
    pub(crate) scissor: [u32; 4],
    pub(crate) instances: Range<u32>,
}

impl PreparedRectDraw {
    /// Draws `next` along with this if one instanced draw can. Returns whether
    /// it does.
    pub(crate) fn try_extend(&mut self, next: &Self) -> bool {
        let continues = self.instances.end == next.instances.start
            && self.pipeline == next.pipeline
            && self.scissor == next.scissor
            && self.stencil_reference == next.stencil_reference;
        if continues {
            self.instances.end = next.instances.end;
        }
        continues
    }
}

#[cfg(test)]
impl DrawRectPass {
    pub(crate) fn test_snapshot(&self) -> RectPassTestSnapshot {
        RectPassTestSnapshot {
            opaque: self.opaque_depth_order.is_some(),
            opaque_depth_order: self.opaque_depth_order,
            explicit_scissor_rect: self.scissor_rect,
            effective_scissor_rect: intersect_scissor_rects(
                self.input.pass_context.logical_scissor_rect(),
                self.scissor_rect,
            ),
            stencil_mode: self.stencil_mode.into(),
            color_write_enabled: self.color_write_enabled,
            clear_target: self.clear_target,
            input_target: self.input.render_target.handle(),
            output_target: self.output.render_target.handle(),
            pass_context: self.input.pass_context,
            ..RectPassTestSnapshot::of_params(&self.params, self.render_mode)
        }
    }
}

#[cfg(test)]
impl RectRunPass {
    pub(crate) fn test_snapshots(&self) -> impl Iterator<Item = RectPassTestSnapshot> + '_ {
        self.rects.iter().map(|rect| RectPassTestSnapshot {
            opaque: rect.opaque_depth_order.is_some(),
            opaque_depth_order: rect.opaque_depth_order,
            explicit_scissor_rect: rect.scissor_rect,
            effective_scissor_rect: intersect_scissor_rects(
                rect.pass_context.logical_scissor_rect(),
                rect.scissor_rect,
            ),
            stencil_mode: rect.stencil_mode.into(),
            color_write_enabled: rect.color_write_enabled,
            clear_target: self.clear_target,
            input_target: self.input.handle(),
            output_target: self.output.handle(),
            pass_context: rect.pass_context,
            ..RectPassTestSnapshot::of_params(&rect.params, rect.render_mode)
        })
    }

    pub(crate) fn test_rect_count(&self) -> usize {
        self.rects.len()
    }
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GradientStopTestSnapshot {
    pub(crate) color_bits: [u32; 4],
    pub(crate) position_bits: [u32; 4],
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GradientPaintTestSnapshot {
    pub(crate) kind: GradientKindGpu,
    pub(crate) axis_bits: [u32; 4],
    pub(crate) repeat: GradientRepeat,
    pub(crate) stops: Vec<GradientStopTestSnapshot>,
}

#[cfg(test)]
impl From<&GradientPaint> for GradientPaintTestSnapshot {
    fn from(paint: &GradientPaint) -> Self {
        Self {
            kind: paint.kind,
            axis_bits: paint.axis.map(f32::to_bits),
            repeat: paint.repeat,
            stops: paint
                .stops
                .iter()
                .map(|stop| GradientStopTestSnapshot {
                    color_bits: stop.color.map(f32::to_bits),
                    position_bits: stop.pos.map(f32::to_bits),
                })
                .collect(),
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RectStencilModeTestSnapshot {
    Disabled,
    Test { clip_id: u8 },
    Increment { clip_id: u8 },
    Decrement { clip_id: u8 },
}

#[cfg(test)]
impl From<RectStencilMode> for RectStencilModeTestSnapshot {
    fn from(mode: RectStencilMode) -> Self {
        match mode {
            RectStencilMode::Disabled => Self::Disabled,
            RectStencilMode::Test { clip_id } => Self::Test { clip_id },
            RectStencilMode::Increment { clip_id } => Self::Increment { clip_id },
            RectStencilMode::Decrement { clip_id } => Self::Decrement { clip_id },
        }
    }
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RectPassTestSnapshot {
    pub(crate) opaque: bool,
    pub(crate) opaque_depth_order: Option<u32>,
    pub(crate) position_bits: [u32; 2],
    pub(crate) size_bits: [u32; 2],
    pub(crate) fill_color_bits: [u32; 4],
    pub(crate) opacity_bits: u32,
    pub(crate) border_width_bits: [u32; 4],
    pub(crate) border_radius_bits: [[u32; 2]; 4],
    pub(crate) border_color_bits: [u32; 4],
    pub(crate) border_side_color_bits: [[u32; 4]; 4],
    pub(crate) use_border_side_colors: bool,
    pub(crate) depth_bits: u32,
    pub(crate) gradient: Option<GradientPaintTestSnapshot>,
    pub(crate) border_gradient: Option<GradientPaintTestSnapshot>,
    pub(crate) mode: RectRenderMode,
    pub(crate) explicit_scissor_rect: Option<[u32; 4]>,
    pub(crate) effective_scissor_rect: Option<[u32; 4]>,
    pub(crate) stencil_mode: RectStencilModeTestSnapshot,
    pub(crate) color_write_enabled: bool,
    pub(crate) clear_target: bool,
    pub(crate) input_target: Option<TextureHandle>,
    pub(crate) output_target: Option<TextureHandle>,
    pub(crate) pass_context: RenderPassContext,
}

#[cfg(test)]
impl RectPassTestSnapshot {
    /// The rectangle's own paint; every other field takes its default.
    fn of_params(params: &RectPassParams, mode: RectRenderMode) -> Self {
        Self {
            opaque: false,
            opaque_depth_order: None,
            position_bits: params.position.map(f32::to_bits),
            size_bits: params.size.map(f32::to_bits),
            fill_color_bits: params.fill_color.map(f32::to_bits),
            opacity_bits: params.opacity.to_bits(),
            border_width_bits: params.border_widths.map(f32::to_bits),
            border_radius_bits: params.border_radii.map(|radius| radius.map(f32::to_bits)),
            border_color_bits: params.border_color.map(f32::to_bits),
            border_side_color_bits: params
                .border_side_colors
                .map(|color| color.map(f32::to_bits)),
            use_border_side_colors: params.use_border_side_colors,
            depth_bits: params.depth.to_bits(),
            gradient: params.gradient.as_ref().map(Into::into),
            border_gradient: params.border_gradient.as_ref().map(Into::into),
            mode,
            explicit_scissor_rect: None,
            effective_scissor_rect: None,
            stencil_mode: RectStencilModeTestSnapshot::Disabled,
            color_write_enabled: true,
            clear_target: false,
            input_target: None,
            output_target: None,
            pass_context: RenderPassContext::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RectStencilMode {
    Disabled,
    Test { clip_id: u8 },
    Increment { clip_id: u8 },
    Decrement { clip_id: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RectRenderMode {
    Combined,
    FillOnly,
    BorderOnly,
}

#[derive(Default)]
pub struct DrawRectInput {
    #[cfg_attr(not(test), allow(dead_code))]
    pub render_target: RenderTargetIn,
    pub pass_context: RenderPassContext,
}

#[derive(Default)]
pub struct DrawRectOutput {
    #[cfg_attr(not(test), allow(dead_code))]
    pub render_target: RenderTargetOut,
}

const OPAQUE_RECT_DEPTH_BUCKETS: u32 = 1 << 20;

impl DrawRectPass {
    pub fn new(params: RectPassParams, input: DrawRectInput, output: DrawRectOutput) -> Self {
        Self {
            params,
            scissor_rect: None,
            stencil_mode: RectStencilMode::Disabled,
            color_write_enabled: true,
            clear_target: false,
            render_mode: RectRenderMode::Combined,
            opaque_depth_order: None,
            input,
            output,
        }
    }

    #[cfg(test)]
    pub fn set_scissor_rect(&mut self, scissor_rect: Option<[u32; 4]>) {
        self.scissor_rect = scissor_rect;
    }

    #[cfg(test)]
    pub fn set_stencil_test(&mut self, clip_id: u8) {
        self.stencil_mode = RectStencilMode::Test { clip_id };
    }

    pub fn set_stencil_increment(&mut self, clip_id: u8) {
        self.stencil_mode = RectStencilMode::Increment { clip_id };
    }

    pub fn set_stencil_decrement(&mut self, clip_id: u8) {
        self.stencil_mode = RectStencilMode::Decrement { clip_id };
    }

    #[cfg(test)]
    pub fn set_clear_target(&mut self, clear_target: bool) {
        self.clear_target = clear_target;
    }

    pub fn set_color_write_enabled(&mut self, enabled: bool) {
        self.color_write_enabled = enabled;
    }

    pub fn set_render_mode(&mut self, mode: RectRenderMode) {
        self.render_mode = mode;
    }

    #[cfg(test)]
    pub fn set_border_width(&mut self, width: f32) {
        self.params.set_border_width(width);
    }

    #[cfg(test)]
    pub fn set_border_radius(&mut self, radius: f32) {
        self.params.set_border_radius(radius);
    }

    pub fn is_opaque_candidate(&self) -> bool {
        const COLOR_ALPHA_THRESHOLD: f32 = 0.999;
        if !self.color_write_enabled {
            return false;
        }
        if !matches!(
            self.stencil_mode,
            RectStencilMode::Disabled | RectStencilMode::Test { .. }
        ) {
            return false;
        }
        // Match the property tree's identity opacity. Even a nearly opaque
        // group must blend in painter order when its fill is drawn directly.
        if self.params.opacity.clamp(0.0, 1.0) != 1.0 {
            return false;
        }
        if !matches!(self.render_mode, RectRenderMode::BorderOnly)
            && self.params.fill_color[3].clamp(0.0, 1.0) < COLOR_ALPHA_THRESHOLD
        {
            return false;
        }
        let side_colors = if self.params.use_border_side_colors {
            self.params.border_side_colors
        } else {
            [self.params.border_color; 4]
        };
        let side_widths = self.params.border_widths;
        if !matches!(self.render_mode, RectRenderMode::FillOnly) {
            for i in 0..4 {
                if side_widths[i] <= 0.0 {
                    continue;
                }
                if side_colors[i][3].clamp(0.0, 1.0) < COLOR_ALPHA_THRESHOLD {
                    return false;
                }
            }
        }
        true
    }

    /// Draws this rectangle with the opaque pipeline, depth-tested at
    /// `depth_order`: a later order draws nearer.
    pub fn set_opaque_depth_order(&mut self, depth_order: u32) {
        self.opaque_depth_order = Some(depth_order);
        self.params.depth = opaque_depth(depth_order);
    }

    pub(crate) fn into_run_rect(self) -> RunRect {
        RunRect {
            params: self.params,
            scissor_rect: self.scissor_rect,
            pass_context: self.input.pass_context,
            stencil_mode: self.stencil_mode,
            color_write_enabled: self.color_write_enabled,
            render_mode: self.render_mode,
            opaque_depth_order: self.opaque_depth_order,
            pipeline_state: std::cell::OnceCell::new(),
            staged: Cell::new(None),
        }
    }
}

fn opaque_depth(order: u32) -> f32 {
    let clamped_order = order.min(OPAQUE_RECT_DEPTH_BUCKETS.saturating_sub(1));
    let t = (clamped_order as f32 + 0.5) / OPAQUE_RECT_DEPTH_BUCKETS as f32;
    (1.0 - t).clamp(0.0, 1.0)
}

#[cfg(test)]
impl RectRunPass {
    /// A run that starts with `rect`.
    pub fn new(rect: DrawRectPass) -> Self {
        Self {
            clear_target: rect.clear_target,
            uses_depth_stencil: rect.input.pass_context.uses_depth_stencil,
            input: rect.input.render_target,
            output: rect.output.render_target,
            rects: vec![rect.into_run_rect()],
            pipelines: Vec::new(),
            prepared: Vec::new(),
        }
    }

    /// Appends `rect` when it declares exactly what this run declares: the
    /// same target, depth/stencil use and load. A clearing rectangle always
    /// starts a run of its own.
    pub(crate) fn try_push(&mut self, rect: DrawRectPass) -> Result<(), DrawRectPass> {
        if self.clear_target
            || rect.clear_target
            || self.uses_depth_stencil != rect.input.pass_context.uses_depth_stencil
            || self.input.handle() != rect.input.render_target.handle()
            || self.output.handle() != rect.output.render_target.handle()
        {
            return Err(rect);
        }
        self.rects.push(rect.into_run_rect());
        Ok(())
    }
}

impl RunRect {
    pub(crate) fn inherit_stencil_clip_if_needed(&mut self) {
        if matches!(self.stencil_mode, RectStencilMode::Disabled)
            && let Some(clip_id) = self.pass_context.stencil_clip_id
        {
            self.stencil_mode = RectStencilMode::Test { clip_id };
            self.pipeline_state.take();
        }
    }

    /// Changes the order of a rectangle that has one already.
    pub(crate) fn set_opaque_depth_order(&mut self, depth_order: u32) {
        if self.opaque_depth_order != Some(depth_order) {
            self.opaque_depth_order = Some(depth_order);
            self.params.depth = opaque_depth(depth_order);
            self.staged.set(None);
        }
    }

    fn variant(&self) -> RectShaderVariant {
        if self.opaque_depth_order.is_some() {
            RectShaderVariant::Opaque
        } else {
            RectShaderVariant::Alpha
        }
    }

    fn pipeline_state(&self) -> RectPipelineState {
        *self
            .pipeline_state
            .get_or_init(|| self.find_pipeline_state())
    }

    fn find_pipeline_state(&self) -> RectPipelineState {
        let variant = self.variant();
        let (stencil_class, stencil_reference) = stencil_class_and_reference(self.stencil_mode);
        let shape = RectShaderShape::detect(
            self.render_mode,
            self.params.fill_color,
            self.params.border_widths,
            self.params.border_color,
            self.params.border_side_colors,
            self.params.use_border_side_colors,
            self.params.border_radii,
            self.params.gradient.is_some(),
            self.params.border_gradient.is_some(),
        );
        RectPipelineState {
            variant,
            stencil_class,
            stencil_reference,
            shape,
            layout_key: rect_resource_cache_key(
                variant,
                stencil_class,
                self.color_write_enabled,
                self.render_mode,
                shape,
            ),
        }
    }

    /// What names this rectangle's pipeline, and its stencil reference. Two
    /// rectangles in one target share a draw only when both agree.
    pub(crate) fn batch_state(&self) -> (u64, Option<u8>) {
        let state = self.pipeline_state();
        (state.layout_key, state.stencil_reference)
    }

    /// Like [`Self::prepare`], but only if the instance the last frame staged
    /// for the same target can stay where it is.
    pub(crate) fn prepare_again(
        &self,
        ctx: &mut PrepareContext<'_, '_>,
        (target, target_id): (&DrawTarget, RectTargetId),
        device: Option<&wgpu::Device>,
        pipelines: &mut Vec<PreparedRectPipeline>,
    ) -> Option<PreparedRect> {
        let staged = self.staged.get()?;
        let StagedRect {
            epoch, instance, ..
        } = staged;
        if staged.target != target_id || !ctx.viewport.keep_rect_instance(epoch, instance) {
            return None;
        }
        self.staged.set(Some(StagedRect {
            epoch: ctx.viewport.rect_instance_epoch(),
            ..staged
        }));
        let draw = PreparedRectDraw {
            pipeline: self.pipeline_index(ctx, target, device?, pipelines),
            stencil_reference: self.pipeline_state().stencil_reference.map(u32::from),
            scissor: staged.scissor,
            instances: instance..instance + 1,
        };
        Some(PreparedRect::Draw(draw))
    }

    /// Notes where [`Self::prepare`] staged the rectangle for `target`.
    pub(crate) fn note_staged(
        &self,
        ctx: &PrepareContext<'_, '_>,
        target: RectTargetId,
        prepared: &PreparedRect,
    ) {
        // Where the stops of a gradient are is up to the frame.
        let has_gradient = self.params.gradient.is_some() || self.params.border_gradient.is_some();
        self.staged.set(match prepared {
            PreparedRect::Draw(draw) if !has_gradient => Some(StagedRect {
                epoch: ctx.viewport.rect_instance_epoch(),
                target,
                instance: draw.instances.start,
                scissor: draw.scissor,
            }),
            PreparedRect::Draw(_) | PreparedRect::Empty => None,
        });
    }

    /// Resolves this rectangle for the frame: appends its instance (and any
    /// gradient stops) to the viewport's per-frame arrays and finds the
    /// pipeline, scissor and stencil reference used when recording. `None`
    /// when no pipeline can exist; recording reports the failure.
    pub(crate) fn prepare(
        &self,
        ctx: &mut PrepareContext<'_, '_>,
        target: &DrawTarget,
        geometry_overlay: bool,
        device: Option<&wgpu::Device>,
        pipelines: &mut Vec<PreparedRectPipeline>,
    ) -> Option<PreparedRect> {
        let (target_w, target_h) = target.meta.physical_size;
        let origin = target.meta.global_origin;
        let logical_origin = target.meta.logical_origin;
        let scale = target.scale;
        let scaled_position = [
            self.params.position[0] * scale - origin.0 as f32 + logical_origin.0 as f32,
            self.params.position[1] * scale - origin.1 as f32 + logical_origin.1 as f32,
        ];
        let scaled_size = [self.params.size[0] * scale, self.params.size[1] * scale];
        // Degenerate rects draw nothing and stage no instance.
        let outer_max = [
            scaled_position[0] + scaled_size[0].max(0.0),
            scaled_position[1] + scaled_size[1].max(0.0),
        ];
        if outer_max[0] <= scaled_position[0] || outer_max[1] <= scaled_position[1] {
            return Some(PreparedRect::Empty);
        }
        let device = device?;
        let scaled_border_widths = self.params.border_widths.map(|v| v * scale);
        let scaled_border_radii = self
            .params
            .border_radii
            .map(|r| [r[0].max(0.0) * scale, r[1].max(0.0) * scale]);
        let border_side_colors = if self.params.use_border_side_colors {
            self.params.border_side_colors
        } else {
            [self.params.border_color; 4]
        };
        let gradient_upload = self.params.gradient.as_ref().and_then(|g| {
            push_gradient_paint_stops(ctx.viewport, g, self.params.opacity).map(|stops_start| {
                GradientUploadInfo {
                    kind: g.kind,
                    repeat: g.repeat,
                    stop_count: g.stops.len() as u32,
                    stops_start_index: stops_start,
                    axis_scaled: scaled_gradient_axis(g, scale, scaled_position),
                }
            })
        });
        let border_gradient_upload = self.params.border_gradient.as_ref().and_then(|g| {
            push_gradient_paint_stops(ctx.viewport, g, self.params.opacity).map(|stops_start| {
                GradientUploadInfo {
                    kind: g.kind,
                    repeat: g.repeat,
                    stop_count: g.stops.len() as u32,
                    stops_start_index: stops_start,
                    axis_scaled: scaled_gradient_axis(g, scale, scaled_position),
                }
            })
        });
        let instance = build_rect_instance(
            scaled_position,
            scaled_size,
            scaled_border_widths,
            scaled_border_radii,
            self.params.fill_color,
            border_side_colors,
            self.params.opacity,
            self.params.depth,
            target_w as f32,
            target_h as f32,
            gradient_upload.as_ref(),
            border_gradient_upload.as_ref(),
        );
        if geometry_overlay {
            let (overlay_w, overlay_h) = ctx.viewport.surface_size();
            let (debug_vertices, debug_indices) = build_rect_debug_overlay_geometry(
                instance,
                [
                    origin.0 as f32 - logical_origin.0 as f32,
                    origin.1 as f32 - logical_origin.1 as f32,
                ],
                overlay_w as f32,
                overlay_h as f32,
                [0.95, 0.2, 0.95, 0.95],
                [1.0, 0.9, 0.25, 0.95],
            );
            if !debug_vertices.is_empty() && !debug_indices.is_empty() {
                let overlay_vertices: Vec<
                    crate::view::render_pass::debug_overlay_pass::DebugOverlayVertex,
                > = debug_vertices
                    .into_iter()
                    .map(|vertex| {
                        crate::view::render_pass::debug_overlay_pass::DebugOverlayVertex {
                            position: vertex.position,
                            color: vertex.color,
                        }
                    })
                    .collect();
                ctx.viewport
                    .push_debug_overlay_geometry(&overlay_vertices, &debug_indices);
            }
        }

        let pipeline = self.pipeline_index(ctx, target, device, pipelines);
        let scissor = resolve_graphics_pass_scissor_to_target_physical(
            scale,
            self.pass_context.scissor_rect,
            self.scissor_rect,
            origin,
            (target_w, target_h),
        )
        .unwrap_or([0, 0, target_w, target_h]);
        let instance = ctx.viewport.push_rect_instance(instance);
        Some(PreparedRect::Draw(PreparedRectDraw {
            pipeline,
            stencil_reference: self.pipeline_state().stencil_reference.map(u32::from),
            scissor,
            instances: instance..instance + 1,
        }))
    }

    /// Which of a run's `pipelines` draws this rectangle, after adding it if
    /// it is not there.
    fn pipeline_index(
        &self,
        ctx: &mut PrepareContext<'_, '_>,
        target: &DrawTarget,
        device: &wgpu::Device,
        pipelines: &mut Vec<PreparedRectPipeline>,
    ) -> usize {
        let RectPipelineState {
            variant,
            stencil_class,
            shape,
            layout_key,
            ..
        } = self.pipeline_state();
        // Format and sample count belong to the target, so within a run the
        // key alone names the pipeline.
        let known = pipelines
            .iter()
            .position(|prepared| prepared.layout_key == layout_key);
        known.unwrap_or_else(|| {
            let desc = RectPipelineDesc {
                layout_key,
                variant,
                stencil_class,
                color_write_enabled: self.color_write_enabled,
                render_mode: self.render_mode,
                shape,
            };
            let (pipeline, bind_group_layout) =
                Self::draw_rect_resources(ctx, target, device, desc);
            pipelines.push(PreparedRectPipeline {
                pipeline,
                bind_group_layout,
                layout_key,
                uses_gradient_stops: shape.has_gradient || shape.has_border_gradient,
            });
            pipelines.len() - 1
        })
    }

    /// The cached pipeline and bind group layout for `layout_key` on
    /// `target`, created when missing.
    fn draw_rect_resources(
        ctx: &mut PrepareContext<'_, '_>,
        target: &DrawTarget,
        device: &wgpu::Device,
        desc: RectPipelineDesc,
    ) -> (BackgroundPipeline, wgpu::BindGroupLayout) {
        with_draw_rect_resources_cache(|cache| {
            let resources = cache.get_or_insert_scoped_with(
                ctx.viewport.render_resource_scope_id(),
                target.pipeline_key(desc.layout_key),
                || create_draw_rect_resources(device, target.format, target.sample_count, desc),
            );
            (
                resources.pipeline.clone(),
                resources.bind_group_layout.clone(),
            )
        })
    }
}

#[cfg(test)]
fn intersect_scissor_rects(a: Option<[u32; 4]>, b: Option<[u32; 4]>) -> Option<[u32; 4]> {
    match (a, b) {
        (None, None) => None,
        (Some(rect), None) | (None, Some(rect)) => Some(rect),
        (Some([ax, ay, aw, ah]), Some([bx, by, bw, bh])) => {
            let a_right = ax.saturating_add(aw);
            let a_bottom = ay.saturating_add(ah);
            let b_right = bx.saturating_add(bw);
            let b_bottom = by.saturating_add(bh);
            let left = ax.max(bx);
            let top = ay.max(by);
            let right = a_right.min(b_right);
            let bottom = a_bottom.min(b_bottom);
            if right <= left || bottom <= top {
                return None;
            }
            Some([left, top, right - left, bottom - top])
        }
    }
}

const RECT_RESOURCES_BASE: u64 = 10;
pub(crate) const RECT_INSTANCE_STRIDE: u64 = std::mem::size_of::<RectInstance>() as u64;
pub(crate) const RECT_INSTANCE_BUFFER_INITIAL_CAPACITY: u64 = 1024 * RECT_INSTANCE_STRIDE;
pub(crate) const GRADIENT_STOP_STRIDE: u64 = 32;
pub(crate) const GRADIENT_STOPS_BUFFER_INITIAL_CAPACITY: u64 = 256 * GRADIENT_STOP_STRIDE;
// The WGSL storage array stride for 18 `vec4<f32>` fields.
const _: () = assert!(RECT_INSTANCE_STRIDE == 18 * 16);
const _: () = assert!(GRADIENT_STOP_STRIDE == std::mem::size_of::<GradientStopGpu>() as u64);

#[derive(Clone, Copy)]
pub struct RenderTargetTag;
pub type RenderTargetIn = InSlot<TextureResource, RenderTargetTag>;
pub type RenderTargetOut = OutSlot<TextureResource, RenderTargetTag>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RectShaderVariant {
    Alpha,
    Opaque,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum RectStencilClass {
    None,
    Test,
    Increment,
    Decrement,
}

#[cfg(test)]
impl GraphicsPass for RectRunPass {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        builder.set_graphics_merge_policy(GraphicsPassMergePolicy::Mergeable);
        // Premultiplied source-over (alpha One, OneMinusSrcAlpha) in every
        // rect pipeline keeps alpha at 1.0 on an opaque target.
        builder.set_color_alpha_effect(crate::view::frame_graph::ColorAlphaEffect::PreservesOpaque);
        for rect in &mut self.rects {
            rect.inherit_stencil_clip_if_needed();
        }
        if builder.texture_target(&self.output).is_some() {
            builder.write_color(
                &self.output,
                if self.clear_target {
                    GraphicsColorAttachmentOps::clear([0.0, 0.0, 0.0, 0.0])
                } else {
                    GraphicsColorAttachmentOps::load()
                },
            );
        } else {
            builder.write_surface_color(if self.clear_target {
                GraphicsColorAttachmentOps::clear([0.0, 0.0, 0.0, 0.0])
            } else {
                GraphicsColorAttachmentOps::load()
            });
        }
        if self.uses_depth_stencil {
            if self.clear_target {
                builder.write_output_depth(crate::view::frame_graph::AttachmentLoadOp::Clear(1.0));
                builder.write_output_stencil(crate::view::frame_graph::AttachmentLoadOp::Clear(0));
            } else {
                builder.read_output_depth();
                builder.read_output_stencil();
            }
        }
    }

    /// Resolves the target once for the whole run, then each rectangle in
    /// order, so instances are staged exactly as separate passes staged them.
    fn prepare(&mut self, ctx: &mut PrepareContext<'_, '_>) {
        self.pipelines.clear();
        self.prepared.clear();
        let target = DrawTarget::of_output(self.output.handle(), self.uses_depth_stencil, ctx);
        let geometry_overlay = ctx.viewport.debug_options().geometry_overlay;
        let device = ctx.viewport.device().cloned();
        self.prepared.reserve(self.rects.len());
        for rect in &self.rects {
            let prepared = rect.prepare(
                ctx,
                &target,
                geometry_overlay,
                device.as_ref(),
                &mut self.pipelines,
            );
            self.prepared.push(prepared);
        }
    }

    /// Queues each prepared instance into the render pass's pending instanced
    /// draw. A rectangle that was never prepared fails the frame and ends
    /// the run, as it ended the group when it was a pass of its own.
    fn execute(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        for index in 0..self.rects.len() {
            match self.prepared.get(index) {
                Some(Some(PreparedRect::Draw(draw))) => {
                    if !ctx.draw_rect_instances(&self.pipelines[draw.pipeline], draw) {
                        ctx.mark_execution_failed();
                        return;
                    }
                }
                Some(Some(PreparedRect::Empty)) => {}
                Some(None) | None => {
                    ctx.mark_execution_failed();
                    return;
                }
            }
        }
    }

    fn name(&self) -> &'static str {
        "RectRunPass"
    }
}

fn rect_resource_cache_key(
    variant: RectShaderVariant,
    stencil_class: RectStencilClass,
    color_write_enabled: bool,
    render_mode: RectRenderMode,
    shape: RectShaderShape,
) -> u64 {
    let variant_id = match variant {
        RectShaderVariant::Alpha => 0_u64,
        RectShaderVariant::Opaque => 1_u64,
    };
    let stencil_id = match stencil_class {
        RectStencilClass::None => 0_u64,
        RectStencilClass::Test => 1_u64,
        RectStencilClass::Increment => 2_u64,
        RectStencilClass::Decrement => 3_u64,
    };
    let color_id = if color_write_enabled { 1_u64 } else { 0_u64 };
    let mode_id = match render_mode {
        RectRenderMode::Combined => 0_u64,
        RectRenderMode::FillOnly => 1_u64,
        RectRenderMode::BorderOnly => 2_u64,
    };
    let border_id = match shape.border {
        super::rect_shader::RectBorderKind::None => 0_u64,
        super::rect_shader::RectBorderKind::Uniform => 1_u64,
        super::rect_shader::RectBorderKind::PerSide => 2_u64,
    };
    let fill_id = if shape.has_fill { 1_u64 } else { 0_u64 };
    let round_id = if shape.rounded { 1_u64 } else { 0_u64 };
    let gradient_id = if shape.has_gradient { 1_u64 } else { 0_u64 };
    let border_gradient_id = if shape.has_border_gradient {
        1_u64
    } else {
        0_u64
    };
    RECT_RESOURCES_BASE
        + variant_id * 1_000_000
        + border_gradient_id * 400_000
        + gradient_id * 200_000
        + stencil_id * 10_000
        + color_id * 1_000
        + mode_id * 100
        + border_id * 16
        + fill_id * 4
        + round_id
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct RectShaderShape {
    pub has_fill: bool,
    pub border: super::rect_shader::RectBorderKind,
    pub rounded: bool,
    pub has_gradient: bool,
    pub has_border_gradient: bool,
}

impl RectShaderShape {
    pub(crate) fn detect(
        render_mode: RectRenderMode,
        fill_color: [f32; 4],
        border_widths: [f32; 4],
        border_color: [f32; 4],
        border_side_colors: [[f32; 4]; 4],
        use_border_side_colors: bool,
        border_radii: [[f32; 2]; 4],
        has_gradient: bool,
        has_border_gradient: bool,
    ) -> Self {
        use super::rect_shader::RectBorderKind;
        let has_any_border_width = border_widths.iter().any(|&w| w > 0.0);
        let effective_sides = if use_border_side_colors {
            border_side_colors
        } else {
            [border_color; 4]
        };
        let border_alpha_zero = effective_sides.iter().all(|c| c[3] <= 0.0);
        let border = if !has_any_border_width || border_alpha_zero {
            RectBorderKind::None
        } else {
            let c0 = effective_sides[0];
            let uniform = effective_sides.iter().all(|c| {
                (c[0] - c0[0]).abs() < 1e-6
                    && (c[1] - c0[1]).abs() < 1e-6
                    && (c[2] - c0[2]).abs() < 1e-6
                    && (c[3] - c0[3]).abs() < 1e-6
            });
            if uniform {
                RectBorderKind::Uniform
            } else {
                RectBorderKind::PerSide
            }
        };
        let rounded = border_radii.iter().any(|r| r[0] > 0.0 || r[1] > 0.0);
        let has_fill = fill_color[3] > 0.0 || has_gradient;
        // Narrow per render_mode so unused axes don't bloat pipeline cache.
        match render_mode {
            RectRenderMode::FillOnly => Self {
                has_fill: true,
                border: RectBorderKind::None,
                rounded,
                has_gradient,
                has_border_gradient: false,
            },
            RectRenderMode::BorderOnly => Self {
                has_fill: false,
                border: if matches!(border, RectBorderKind::None) {
                    RectBorderKind::Uniform
                } else {
                    border
                },
                rounded,
                has_gradient: false,
                has_border_gradient,
            },
            RectRenderMode::Combined => Self {
                has_fill,
                border,
                rounded,
                has_gradient,
                has_border_gradient,
            },
        }
    }
}

fn stencil_class_and_reference(stencil_mode: RectStencilMode) -> (RectStencilClass, Option<u8>) {
    match stencil_mode {
        RectStencilMode::Disabled => (RectStencilClass::None, None),
        RectStencilMode::Test { clip_id } => (RectStencilClass::Test, Some(clip_id)),
        RectStencilMode::Increment { clip_id } => (RectStencilClass::Increment, Some(clip_id)),
        RectStencilMode::Decrement { clip_id } => (RectStencilClass::Decrement, Some(clip_id)),
    }
}

#[derive(Default, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct DebugVertex {
    position: [f32; 2],
    color: [f32; 4],
}

/// One rectangle in the per-frame instance storage buffer. The layout matches
/// `RectInstance` in rect.wgsl (an array element, 16-byte aligned fields).
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(crate) struct RectInstance {
    // [min_x, min_y, max_x, max_y] in physical pixels
    outer_rect: [f32; 4],
    inner_rect: [f32; 4],
    // corner order: TL, TR, BR, BL
    outer_rx: [f32; 4],
    outer_ry: [f32; 4],
    inner_rx: [f32; 4],
    inner_ry: [f32; 4],
    // [left, top, right, bottom]
    border_widths: [f32; 4],
    // flags.x: has_inner (0/1), flags.y: depth, flags.zw reserved.
    flags: [f32; 4],
    // linear-space, straight alpha (premultiply in shader)
    fill_color: [f32; 4],
    border_left: [f32; 4],
    border_top: [f32; 4],
    border_right: [f32; 4],
    border_bottom: [f32; 4],
    // [w, h, inv_w, inv_h]
    screen_size: [f32; 4],
    // x: gradient_kind (0=none, 1=linear, 2=radial, 3=conic)
    // y: stop_count, z: repeat (0=once, 1=repeat, 2=mirror), w: stops_start_index (as f32)
    gradient_info: [f32; 4],
    // Linear: [p0.x, p0.y, p1.x, p1.y] in physical pixels.
    // Radial: [cx, cy, rx, ry].
    // Conic:  [cx, cy, from_angle_rad, 0].
    gradient_axis: [f32; 4],
    // Same layout as gradient_info / gradient_axis, but for border paint.
    border_gradient_info: [f32; 4],
    border_gradient_axis: [f32; 4],
}

/// Everything about a pipeline but the target it draws into.
#[derive(Clone, Copy)]
struct RectPipelineDesc {
    layout_key: u64,
    variant: RectShaderVariant,
    stencil_class: RectStencilClass,
    color_write_enabled: bool,
    render_mode: RectRenderMode,
    shape: RectShaderShape,
}

pub(crate) struct DrawRectResources {
    /// Browsers build pipelines in place, and none ahead of time.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    desc: RectPipelineDesc,
    pipeline: BackgroundPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
}

fn create_draw_rect_resources(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    sample_count: u32,
    desc: RectPipelineDesc,
) -> DrawRectResources {
    let RectPipelineDesc {
        variant,
        stencil_class,
        color_write_enabled,
        render_mode,
        shape,
        ..
    } = desc;
    // Binding 0 is the frame's instance array, indexed by `instance_index`.
    // A solid shader never reads gradient stops, so it omits binding 1 rather
    // than binding an unused dummy. The shape is also part of the
    // resource/layout cache key, so gradient variants stay distinct.
    let mut entries = vec![wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: NonZeroU64::new(RECT_INSTANCE_STRIDE),
        },
        count: None,
    }];
    if shape.has_gradient || shape.has_border_gradient {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
    }
    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("DrawRect Bind Group Layout"),
        entries: &entries,
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("DrawRect Pipeline Layout"),
        bind_group_layouts: &[Some(&bind_group_layout)],
        immediate_size: 0,
    });

    // Composing the shader and compiling the pipeline dominate a variant's
    // first use; the layouts above are cheap and prepare needs them now.
    let pipeline = BackgroundPipeline::request(device, move |device| {
        create_rect_pipeline(
            device,
            &pipeline_layout,
            format,
            sample_count,
            variant,
            stencil_class,
            color_write_enabled,
            render_mode,
            shape,
        )
    });

    DrawRectResources {
        desc,
        pipeline,
        bind_group_layout,
    }
}

#[allow(clippy::too_many_arguments)]
fn create_rect_pipeline(
    device: &wgpu::Device,
    pipeline_layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    sample_count: u32,
    variant: RectShaderVariant,
    stencil_class: RectStencilClass,
    color_write_enabled: bool,
    render_mode: RectRenderMode,
    shape: RectShaderShape,
) -> wgpu::RenderPipeline {
    use super::rect_shader::{RectShaderKey, build_rect_shader};
    let shader = build_rect_shader(
        device,
        RectShaderKey {
            has_fill: shape.has_fill,
            border: shape.border,
            rounded: shape.rounded,
            opaque: matches!(variant, RectShaderVariant::Opaque),
            pass: render_mode,
            has_gradient: shape.has_gradient,
            has_border_gradient: shape.has_border_gradient,
        },
    );

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("DrawRect Pipeline"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: match variant {
                    RectShaderVariant::Alpha => Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    RectShaderVariant::Opaque => Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                },
                write_mask: if color_write_enabled {
                    wgpu::ColorWrites::ALL
                } else {
                    wgpu::ColorWrites::empty()
                },
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: Some(match (variant, stencil_class) {
            (RectShaderVariant::Alpha, RectStencilClass::None) => wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24PlusStencil8,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            },
            (RectShaderVariant::Opaque, RectStencilClass::None) => wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24PlusStencil8,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            },
            (_, RectStencilClass::Test) => wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24PlusStencil8,
                depth_write_enabled: Some(matches!(variant, RectShaderVariant::Opaque)),
                depth_compare: if matches!(variant, RectShaderVariant::Opaque) {
                    Some(wgpu::CompareFunction::LessEqual)
                } else {
                    Some(wgpu::CompareFunction::Always)
                },
                stencil: wgpu::StencilState {
                    front: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Equal,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::Keep,
                    },
                    back: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Equal,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::Keep,
                    },
                    read_mask: 0xFF,
                    write_mask: 0xFF,
                },
                bias: wgpu::DepthBiasState::default(),
            },
            (_, RectStencilClass::Increment) => wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24PlusStencil8,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState {
                    front: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Equal,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::IncrementClamp,
                    },
                    back: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Equal,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::IncrementClamp,
                    },
                    read_mask: 0xFF,
                    write_mask: 0xFF,
                },
                bias: wgpu::DepthBiasState::default(),
            },
            (_, RectStencilClass::Decrement) => wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24PlusStencil8,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState {
                    front: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Equal,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::DecrementClamp,
                    },
                    back: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Equal,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::DecrementClamp,
                    },
                    read_mask: 0xFF,
                    write_mask: 0xFF,
                },
                bias: wgpu::DepthBiasState::default(),
            },
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview_mask: None,
        cache: None,
    })
}

fn build_rect_debug_overlay_geometry(
    params: RectInstance,
    global_origin: [f32; 2],
    screen_w: f32,
    screen_h: f32,
    edge_color: [f32; 4],
    point_color: [f32; 4],
) -> (Vec<DebugVertex>, Vec<u32>) {
    let mut out_vertices = Vec::new();
    let mut out_indices = Vec::new();
    let [left, top, right, bottom] = params.outer_rect;
    let left = left + global_origin[0];
    let top = top + global_origin[1];
    let right = right + global_origin[0];
    let bottom = bottom + global_origin[1];
    if right <= left || bottom <= top {
        return (out_vertices, out_indices);
    }

    let corners = [[left, top], [right, top], [right, bottom], [left, bottom]];
    let mut edges = FxHashSet::default();
    for (u, v) in [(0_u32, 1_u32), (1, 2), (2, 3), (3, 0)] {
        edges.insert((u, v));
    }

    for (u, v) in edges {
        append_debug_line_quad(
            &mut out_vertices,
            &mut out_indices,
            corners[u as usize],
            corners[v as usize],
            1.5,
            edge_color,
            screen_w,
            screen_h,
        );
    }

    for corner in corners {
        append_debug_point_quad(
            &mut out_vertices,
            &mut out_indices,
            corner,
            4.0,
            point_color,
            screen_w,
            screen_h,
        );
    }

    (out_vertices, out_indices)
}

fn append_debug_line_quad(
    vertices: &mut Vec<DebugVertex>,
    indices: &mut Vec<u32>,
    p0: [f32; 2],
    p1: [f32; 2],
    thickness_px: f32,
    color: [f32; 4],
    screen_w: f32,
    screen_h: f32,
) {
    let dx = p1[0] - p0[0];
    let dy = p1[1] - p0[1];
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 1e-5 {
        return;
    }
    let nx = -dy / len;
    let ny = dx / len;
    let hw = thickness_px * 0.5;
    let offset = [nx * hw, ny * hw];
    let quad = [
        [p0[0] + offset[0], p0[1] + offset[1]],
        [p0[0] - offset[0], p0[1] - offset[1]],
        [p1[0] - offset[0], p1[1] - offset[1]],
        [p1[0] + offset[0], p1[1] + offset[1]],
    ];
    append_debug_quad(vertices, indices, quad, color, screen_w, screen_h);
}

fn append_debug_point_quad(
    vertices: &mut Vec<DebugVertex>,
    indices: &mut Vec<u32>,
    center: [f32; 2],
    size_px: f32,
    color: [f32; 4],
    screen_w: f32,
    screen_h: f32,
) {
    let h = size_px * 0.5;
    let quad = [
        [center[0] - h, center[1] - h],
        [center[0] + h, center[1] - h],
        [center[0] + h, center[1] + h],
        [center[0] - h, center[1] + h],
    ];
    append_debug_quad(vertices, indices, quad, color, screen_w, screen_h);
}

fn append_debug_quad(
    vertices: &mut Vec<DebugVertex>,
    indices: &mut Vec<u32>,
    quad: [[f32; 2]; 4],
    color: [f32; 4],
    screen_w: f32,
    screen_h: f32,
) {
    let base = vertices.len() as u32;
    for point in quad {
        vertices.push(DebugVertex {
            position: pixel_to_ndc(point[0], point[1], screen_w, screen_h),
            color,
        });
    }
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn pixel_to_ndc(x: f32, y: f32, screen_w: f32, screen_h: f32) -> [f32; 2] {
    let nx = x / screen_w.max(1.0);
    let ny = y / screen_h.max(1.0);
    [nx * 2.0 - 1.0, 1.0 - ny * 2.0]
}

crate::view::frame_graph::static_resource_cache! {
    fn with_draw_rect_resources_cache -> ResourceCache<DrawRectResources>
}

pub fn begin_draw_rect_resources_frame() {
    with_draw_rect_resources_cache(|_cache| {});
}

pub(super) fn release_scope(scope: u64) {
    with_draw_rect_resources_cache(|cache| cache.clear_scope(scope));
}

/// Requests every pipeline there is for any target also for one of `format`,
/// and adds those to `requested`.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn prepare_format(
    scope: u64,
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    requested: &mut Vec<BackgroundPipeline>,
) {
    with_draw_rect_resources_cache(|cache| {
        let used = cache
            .scope_values_mut(scope)
            .map(|resources| resources.desc);
        for desc in used.collect::<Vec<_>>() {
            let key = super::render_target::pipeline_key(desc.layout_key, format, 1);
            let resources = cache.get_or_insert_scoped_with(scope, key, || {
                create_draw_rect_resources(device, format, 1, desc)
            });
            requested.push(resources.pipeline.clone());
        }
    });
}

type CornerRadii = [[f32; 2]; 4]; // TL, TR, BR, BL

/// The widths of a border, left, right, top and bottom, as a box of `size` has
/// room for them. Opposite sides that are wider than the box together shrink by
/// the same factor, until they fill it.
pub(crate) fn fit_border_widths(widths: [f32; 4], size: [f32; 2]) -> [f32; 4] {
    let fit = |start: f32, end: f32, room: f32| {
        let (start, end, room) = (start.max(0.0), end.max(0.0), room.max(0.0));
        if start + end <= room {
            return (start, end);
        }
        let start = room * (start / (start + end));
        (start, room - start)
    };
    let [left, right, top, bottom] = widths;
    let (left, right) = fit(left, right, size[0]);
    let (top, bottom) = fit(top, bottom, size[1]);
    [left, right, top, bottom]
}

fn build_rect_instance(
    position: [f32; 2],
    size: [f32; 2],
    border_widths_lr_tb: [f32; 4], // [left,right,top,bottom]
    mut outer_radii: CornerRadii,
    mut fill_color: [f32; 4],
    border_side_colors_lr_tb: [[f32; 4]; 4], // [left,right,top,bottom]
    opacity: f32,
    depth: f32,
    screen_w: f32,
    screen_h: f32,
    gradient: Option<&GradientUploadInfo>,
    border_gradient: Option<&GradientUploadInfo>,
) -> RectInstance {
    let width = size[0].max(0.0);
    let height = size[1].max(0.0);

    let outer_min = [position[0], position[1]];
    let outer_max = [position[0] + width, position[1] + height];

    let [b_left, b_right, b_top, b_bottom] =
        fit_border_widths(border_widths_lr_tb, [width, height]);

    normalize_corner_radii_css_xy(&mut outer_radii, width, height);

    let mut inner_min = [outer_min[0] + b_left, outer_min[1] + b_top];
    let mut inner_max = [outer_max[0] - b_right, outer_max[1] - b_bottom];
    let inner_w = (inner_max[0] - inner_min[0]).max(0.0);
    let inner_h = (inner_max[1] - inner_min[1]).max(0.0);

    let mut inner_radii = [
        [
            (outer_radii[0][0] - b_left).max(0.0),
            (outer_radii[0][1] - b_top).max(0.0),
        ],
        [
            (outer_radii[1][0] - b_right).max(0.0),
            (outer_radii[1][1] - b_top).max(0.0),
        ],
        [
            (outer_radii[2][0] - b_right).max(0.0),
            (outer_radii[2][1] - b_bottom).max(0.0),
        ],
        [
            (outer_radii[3][0] - b_left).max(0.0),
            (outer_radii[3][1] - b_bottom).max(0.0),
        ],
    ];

    // What is less than this comes from rounding.
    const MIN_INNER_SIZE: f32 = 1e-3;
    let has_inner = inner_w > MIN_INNER_SIZE && inner_h > MIN_INNER_SIZE;
    if has_inner {
        normalize_corner_radii_css_xy(&mut inner_radii, inner_w, inner_h);
    } else {
        inner_radii = [[0.0, 0.0]; 4];
        // An empty rect still covers half of the pixels it goes through, which
        // would leave a line in the border. Beside the box it covers none.
        inner_min = [outer_min[0] - 1e3, outer_min[1] - 1e3];
        inner_max = inner_min;
    }

    let opacity = opacity.clamp(0.0, 1.0);
    fill_color[3] *= opacity;

    let mut border_left = border_side_colors_lr_tb[0];
    let mut border_right = border_side_colors_lr_tb[1];
    let mut border_top = border_side_colors_lr_tb[2];
    let mut border_bottom = border_side_colors_lr_tb[3];
    border_left[3] *= opacity;
    border_right[3] *= opacity;
    border_top[3] *= opacity;
    border_bottom[3] *= opacity;

    fn gradient_uniform(g: Option<&GradientUploadInfo>) -> ([f32; 4], [f32; 4]) {
        let mut info = [0.0_f32; 4];
        let mut axis = [0.0_f32; 4];
        if let Some(g) = g {
            info[0] = match g.kind {
                GradientKindGpu::Linear => 1.0,
                GradientKindGpu::Radial => 2.0,
                GradientKindGpu::Conic => 3.0,
            };
            info[1] = g.stop_count as f32;
            info[2] = match g.repeat {
                GradientRepeat::Once => 0.0,
                GradientRepeat::Repeat => 1.0,
                GradientRepeat::Mirror => 2.0,
            };
            info[3] = g.stops_start_index as f32;
            axis = g.axis_scaled;
        }
        (info, axis)
    }
    let (gradient_info, gradient_axis) = gradient_uniform(gradient);
    let (border_gradient_info, border_gradient_axis) = gradient_uniform(border_gradient);

    RectInstance {
        outer_rect: [outer_min[0], outer_min[1], outer_max[0], outer_max[1]],
        inner_rect: [inner_min[0], inner_min[1], inner_max[0], inner_max[1]],
        outer_rx: [
            outer_radii[0][0],
            outer_radii[1][0],
            outer_radii[2][0],
            outer_radii[3][0],
        ],
        outer_ry: [
            outer_radii[0][1],
            outer_radii[1][1],
            outer_radii[2][1],
            outer_radii[3][1],
        ],
        inner_rx: [
            inner_radii[0][0],
            inner_radii[1][0],
            inner_radii[2][0],
            inner_radii[3][0],
        ],
        inner_ry: [
            inner_radii[0][1],
            inner_radii[1][1],
            inner_radii[2][1],
            inner_radii[3][1],
        ],
        border_widths: [b_left, b_top, b_right, b_bottom],
        flags: [if has_inner { 1.0 } else { 0.0 }, depth, 0.0, 0.0],
        fill_color,
        border_left,
        border_top,
        border_right,
        border_bottom,
        screen_size: [
            screen_w,
            screen_h,
            1.0 / screen_w.max(1.0),
            1.0 / screen_h.max(1.0),
        ],
        gradient_info,
        gradient_axis,
        border_gradient_info,
        border_gradient_axis,
    }
}

/// Gradient paint axis resolved to physical pixels plus the frame's gradient
/// stop array start index for this draw's stops.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GradientUploadInfo {
    pub kind: GradientKindGpu,
    pub repeat: GradientRepeat,
    pub stop_count: u32,
    pub stops_start_index: u32,
    pub axis_scaled: [f32; 4],
}

fn push_gradient_paint_stops(
    viewport: &mut crate::view::viewport::Viewport,
    paint: &GradientPaint,
    opacity: f32,
) -> Option<u32> {
    let opacity = opacity.clamp(0.0, 1.0);
    viewport.push_gradient_stops(paint.stops.iter().map(|stop| {
        let mut stop = *stop;
        stop.color[3] *= opacity;
        stop
    }))
}

fn scaled_gradient_axis(paint: &GradientPaint, scale: f32, origin: [f32; 2]) -> [f32; 4] {
    let a = paint.axis;
    match paint.kind {
        GradientKindGpu::Linear => [
            origin[0] + a[0] * scale,
            origin[1] + a[1] * scale,
            origin[0] + a[2] * scale,
            origin[1] + a[3] * scale,
        ],
        GradientKindGpu::Radial => [
            origin[0] + a[0] * scale,
            origin[1] + a[1] * scale,
            a[2] * scale,
            a[3] * scale,
        ],
        GradientKindGpu::Conic => [
            origin[0] + a[0] * scale,
            origin[1] + a[1] * scale,
            a[2],
            0.0,
        ],
    }
}

fn normalize_corner_radii_css_xy(radii: &mut CornerRadii, width: f32, height: f32) {
    let w = width.max(0.0);
    let h = height.max(0.0);
    if w <= 0.0 || h <= 0.0 {
        *radii = [[0.0, 0.0]; 4];
        return;
    }

    for r in radii.iter_mut() {
        r[0] = r[0].max(0.0);
        r[1] = r[1].max(0.0);
    }

    let sum_top_x = radii[0][0] + radii[1][0];
    let sum_bottom_x = radii[3][0] + radii[2][0];
    let sum_left_y = radii[0][1] + radii[3][1];
    let sum_right_y = radii[1][1] + radii[2][1];

    let sx = [
        if sum_top_x > 0.0 { w / sum_top_x } else { 1.0 },
        if sum_bottom_x > 0.0 {
            w / sum_bottom_x
        } else {
            1.0
        },
    ]
    .into_iter()
    .fold(1.0_f32, f32::min)
    .min(1.0);

    let sy = [
        if sum_left_y > 0.0 {
            h / sum_left_y
        } else {
            1.0
        },
        if sum_right_y > 0.0 {
            h / sum_right_y
        } else {
            1.0
        },
    ]
    .into_iter()
    .fold(1.0_f32, f32::min)
    .min(1.0);

    for r in radii.iter_mut() {
        r[0] *= sx;
        r[1] *= sy;
    }
}

#[cfg(test)]
mod tests;
