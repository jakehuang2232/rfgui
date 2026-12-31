//! Draws what a target holds so far once more, blurred and with other colors.
//!
//! A command cannot read the target it draws into, so passes of their own copy
//! the part that is needed, smaller for a large blur, and blur the copy. They
//! read the target between the commands before and after.

use bytemuck::{Pod, Zeroable};
use glam::{DMat3, DVec2, DVec3, Mat3};

use super::background_pipeline::BackgroundPipeline;
use super::blur_module::add_blur_generators;
use super::composite_layer_pass::{
    CompositeLayerStencilMode, LayerIn, composite_layer_depth_stencil_state,
};
use super::draw_rect_pass::RenderTargetOut;
use super::render_target::{
    DrawTarget, GraphicsPassContext, GraphicsPassScissor, pipeline_key, render_target_format,
    render_target_view, resolve_graphics_pass_scissor_to_target_physical,
};
use super::{GraphicsCtx, GraphicsPass, create_transient_buffer};
use crate::style::{BackdropLook, ColorMatrix, GlassLook};
use crate::view::frame_graph::render_command::DrawBackdrop;
use crate::view::frame_graph::scene::targets::backdrops::{Backdrops, PictureTexture, PictureUse};
use crate::view::frame_graph::scene::targets::behind::Fade;
use crate::view::frame_graph::scene::targets::changes::Area;
use crate::view::frame_graph::schedule::input::TargetId;
use crate::view::frame_graph::slot::OutSlot;
use crate::view::frame_graph::texture_resource::TextureHandle;
use crate::view::frame_graph::{
    BufferDesc, BufferReadUsage, BufferResource, FrameGraph, FrameResourceContext,
    GraphicsColorAttachmentOps, GraphicsPassBuilder, GraphicsPassMergePolicy, PrepareContext,
    TextureDesc,
};

const BACKDROP_RESOURCES: u64 = 203;

/// More would blur nearly any target to a single color.
const MAX_RADIUS: f32 = 2048.0;

/// How far the colors come apart at most, as a share of how far the glass
/// bends the picture.
const MAX_DISPERSION: f32 = 0.25;

/// How far the outermost edge of glass that is 1 thick bends the picture: the
/// tangent of what a ray along the surface turns by.
const MAX_BEND: f32 = 1.118_034;

/// Where a target shows a backdrop.
pub(crate) struct BackdropPlace {
    /// Position and size.
    pub(crate) rect: [f32; 4],
    /// Top left, top right, bottom right, bottom left.
    pub(crate) radii: [f32; 4],
    /// From where `rect` is into physical pixels of the target.
    pub(crate) to_pixels: DMat3,
    pub(crate) pass_context: GraphicsPassContext,
    /// For one that something with an opacity comes on top of.
    pub(crate) fade: Option<Fade>,
}

/// Adds the passes and the command. Nothing where the target cannot show it.
pub(crate) fn draw_backdrop(
    graph: &mut FrameGraph,
    target: TargetId,
    place: BackdropPlace,
    look: &BackdropLook,
    backdrops: &mut Backdrops,
) {
    let Some(list) = graph.list_mut(target) else {
        return;
    };
    let (color, clear) = (list.color, list.clear);
    let Some(desc) = graph.texture_desc(color) else {
        return;
    };
    if desc.sample_count() != 1 {
        return;
    }
    let Some((bounds, scale)) = place.in_pixels() else {
        return;
    };
    let target_size = [desc.width(), desc.height()];
    let Some(visible) = visible_part(bounds, place.pass_context.scissor_rect, target_size) else {
        return;
    };
    let blurs: Vec<_> = look
        .blurs
        .iter()
        .map(|blur| (blur.colors, (blur.radius * scale).min(MAX_RADIUS)))
        .collect();
    let glass = look.glass.map(|glass| place.fit(glass));
    let bent = glass.map_or(0.0, |glass| place.reach(glass));
    let read = grown_within(visible, bent, bounds);
    let picture = Picture {
        part: Part::around(read, &blurs, graph.max_texture_dimension_2d()),
        blurs,
        target_size,
        clear,
        format: desc.format(),
    };
    let [start, end] = visible;
    let texture = match backdrops.find(&picture, Area { start, end }) {
        PictureUse::Made(texture) => Some(texture),
        PictureUse::Reuse(kept) => picture.declare(graph, Some(kept)).handle(),
        PictureUse::Make(kept) => picture.make(graph, color, kept),
    };
    let Some(texture) = texture else {
        return;
    };
    backdrops.note(texture);
    graph.draw_backdrop(
        target,
        DrawBackdrop {
            source: texture,
            origin: picture.part.start,
            texel: picture.part.texel as f32,
            bounds,
            rect: place.rect,
            radii: place.radii,
            to_local: place.to_pixels.inverse().as_mat3(),
            colors: look.colors,
            glass,
            fade: place.fade,
            pass_context: place.pass_context,
        },
    );
}

impl BackdropPlace {
    /// The pixels it can touch, as position and size, and how many of them a
    /// length of 1 covers there. `None` if it has no place.
    fn in_pixels(&self) -> Option<([f32; 4], f32)> {
        let [x, y, width, height] = self.rect.map(f64::from);
        let to_pixels = |x, y| {
            let point = self.to_pixels * DVec3::new(x, y, 1.0);
            (point.z > 0.0).then(|| (point.truncate() / point.z, point.z))
        };
        let (mut min, mut max) = (DVec2::INFINITY, DVec2::NEG_INFINITY);
        for (x, y) in [
            (x, y),
            (x + width, y),
            (x, y + height),
            (x + width, y + height),
        ] {
            let (corner, _) = to_pixels(x, y)?;
            min = min.min(corner);
            max = max.max(corner);
        }
        // The edge is antialiased.
        let (min, size) = (min - 1.0, max - min + 2.0);
        let (_, w) = to_pixels(x + width * 0.5, y + height * 0.5)?;
        // The square root of how much an area grows.
        let scale = (self.to_pixels.determinant() / (w * w * w)).abs().sqrt();
        let bounds = [min.x, min.y, size.x, size.y].map(|value| value as f32);
        let is_finite = bounds
            .iter()
            .chain([&(scale as f32)])
            .all(|it| it.is_finite());
        (is_finite && scale > 0.0).then_some((bounds, scale as f32))
    }

    /// The glass in this rectangle, which its edges at most fill, and which
    /// shows nothing from outside of it. `refraction` becomes how far glass
    /// that is 1 thick would have to bend the picture as often.
    fn fit(&self, glass: GlassLook) -> GlassLook {
        let [_, _, width, height] = self.rect;
        let shorter = width.min(height);
        let depth = glass.depth.min(shorter * 0.5);
        let dispersion = glass.dispersion * MAX_DISPERSION;
        let most = shorter / (MAX_BEND * (1.0 + dispersion));
        GlassLook {
            depth,
            refraction: (glass.refraction * depth).min(most),
            dispersion,
            ..glass
        }
    }

    /// How many pixels away, at most, it takes the picture from.
    fn reach(&self, glass: GlassLook) -> f32 {
        let [x, y, width, height] = self.rect.map(f64::from);
        let center = self.to_pixels * DVec3::new(x + width * 0.5, y + height * 0.5, 1.0);
        let at = center.truncate() / center.z;
        let axis = |column: DVec3| (column.truncate() - at * column.z) / center.z;
        let (right, below) = (axis(self.to_pixels.x_axis), axis(self.to_pixels.y_axis));
        // How much it stretches the longest a length can get.
        let sum = right.length_squared() + below.length_squared();
        let area = right.perp_dot(below);
        let stretch = ((sum + (sum * sum - 4.0 * area * area).max(0.0).sqrt()) * 0.5).sqrt();
        let furthest = glass.refraction * MAX_BEND * (1.0 + glass.dispersion);
        furthest * stretch as f32
    }
}

/// `part` with `margin` around it, but no more than there is of `bounds`.
fn grown_within(
    [start, end]: [[f32; 2]; 2],
    margin: f32,
    [x, y, width, height]: [f32; 4],
) -> [[f32; 2]; 2] {
    let (first, last) = ([x, y], [x + width, y + height]);
    [
        std::array::from_fn(|axis| (start[axis] - margin).max(first[axis]).min(start[axis])),
        std::array::from_fn(|axis| (end[axis] + margin).min(last[axis]).max(end[axis])),
    ]
}

/// What of these pixels shows, from start to end.
fn visible_part(
    [x, y, width, height]: [f32; 4],
    scissor: Option<GraphicsPassScissor>,
    target_size: [u32; 2],
) -> Option<[[f32; 2]; 2]> {
    let mut start = [x, y].map(|value| value.floor().max(0.0));
    let mut end = [x + width, y + height].map(|value| value.ceil());
    for axis in 0..2 {
        end[axis] = end[axis].min(target_size[axis] as f32);
    }
    if let Some(GraphicsPassScissor::TargetPhysical([x, y, width, height])) = scissor {
        let (from, size) = ([x, y], [width, height]);
        for axis in 0..2 {
            start[axis] = start[axis].max(from[axis] as f32);
            end[axis] = end[axis].min(from[axis].saturating_add(size[axis]) as f32);
        }
    }
    (start[0] < end[0] && start[1] < end[1]).then_some([start, end])
}

/// How many pixels of the target, across, one pixel of the copy stands for
/// when that is blurred by `radius`. The blur then covers 14 pixels of the
/// copy at most.
fn texel_for(radius: f32) -> u32 {
    let mut texel = if radius >= 12.0 { 2 } else { 1 };
    while radius / texel as f32 >= 14.0 {
        texel *= 2;
    }
    texel
}

/// What a backdrop shows, before its last change of colors. The same one,
/// from a target that holds the same in its area, has the same pixels.
#[derive(Clone, PartialEq)]
pub(crate) struct Picture {
    part: Part,
    /// In physical pixels, each with the change of colors before it.
    blurs: Vec<(Option<ColorMatrix>, f32)>,
    target_size: [u32; 2],
    /// Below everything in the target.
    clear: [f64; 4],
    format: wgpu::TextureFormat,
}

impl Picture {
    /// What it needs of the target.
    pub(crate) fn area(&self) -> Area {
        let Part {
            start, size, texel, ..
        } = self.part;
        Area {
            start,
            end: [0, 1].map(|axis| start[axis] + size[axis] as f32 * texel as f32),
        }
    }

    pub(crate) fn desc(&self) -> TextureDesc {
        let size = self.part.size_with(self.part.texel);
        picture_desc(size, self.format, "Backdrop Picture")
    }

    fn declare(&self, graph: &mut FrameGraph, kept: Option<PictureTexture>) -> RenderTargetOut {
        match kept {
            Some(kept) => graph.declare_persistent_texture_internal(self.desc(), kept.into()),
            None => graph.declare_texture(self.desc()),
        }
    }

    /// Adds the passes that make it from `target`.
    fn make(
        &self,
        graph: &mut FrameGraph,
        target: TextureHandle,
        kept: Option<PictureTexture>,
    ) -> Option<TextureHandle> {
        let result = self.declare(graph, kept);
        let mut copy = Copy {
            texture: target,
            origin: [0.0; 2],
            size: self.target_size,
            texel: 1,
        };
        if self.blurs.is_empty() {
            copy.shrink(graph, self, 1, None, Some(result))?;
        }
        for (index, &(colors, radius)) in self.blurs.iter().enumerate() {
            let texel = texel_for(radius).max(copy.texel);
            copy.shrink(graph, self, texel, colors, None)?;
            let is_last = index + 1 == self.blurs.len();
            copy.blur(
                graph,
                self,
                radius / texel as f32,
                is_last.then_some(result),
            )?;
        }
        Some(copy.texture)
    }
}

/// The part of the target that is copied.
#[derive(Clone, PartialEq)]
struct Part {
    start: [f32; 2],
    /// In texels of the smallest copy.
    size: [u32; 2],
    /// Of the smallest copy.
    texel: u32,
    max_size: u32,
}

impl Part {
    /// What blurs of `radii` read to give the pixels between `start` and
    /// `end`.
    fn around(
        [start, end]: [[f32; 2]; 2],
        blurs: &[(Option<ColorMatrix>, f32)],
        max_size: u32,
    ) -> Self {
        let radii = blurs.iter().map(|&(_, radius)| radius);
        let texel = radii.clone().map(texel_for).max().unwrap_or(1);
        let across = texel as f32;
        // Every blur reads whole texels, and the last copy is enlarged.
        let margin = match blurs {
            [] => 0.0,
            _ => (radii.sum::<f32>() / across).ceil() + 1.0 + blurs.len() as f32,
        };
        // Texels start at multiples of their size, wherever the element is.
        // Otherwise the picture would flicker while the element moves.
        let start = start.map(|value| ((value / across).floor() - margin) * across);
        let size = [0, 1].map(|axis| {
            let texels = ((end[axis] - start[axis]) / across).ceil() + margin;
            texels as u32
        });
        Self {
            start,
            size,
            texel,
            max_size,
        }
    }

    /// The size of a copy whose texels cover `texel` pixels.
    fn size_with(&self, texel: u32) -> [u32; 2] {
        self.size
            .map(|size| (size * (self.texel / texel)).clamp(1, self.max_size))
    }
}

/// A picture of the target, or the target itself.
#[derive(Clone, Copy)]
struct Copy {
    texture: TextureHandle,
    /// Where its first texel starts in the target.
    origin: [f32; 2],
    size: [u32; 2],
    /// How many pixels of the target each texel covers across.
    texel: u32,
}

impl Copy {
    /// Goes on with a copy of the picture's part whose texels cover `texel`
    /// pixels, in `result` if there is one. `colors` change before anything
    /// mixes them further. `None` if there is no texture for it.
    fn shrink(
        &mut self,
        graph: &mut FrameGraph,
        picture: &Picture,
        texel: u32,
        mut colors: Option<ColorMatrix>,
        result: Option<RenderTargetOut>,
    ) -> Option<()> {
        let Part { start, .. } = picture.part;
        loop {
            // Four samples between texels cover 4 x 4 of them.
            let step = (texel / self.texel).min(4);
            let next = self.texel * step;
            let size = picture.part.size_with(next);
            let output = match result {
                Some(result) if next >= texel => result,
                _ => graph.declare_texture(picture_desc(size, picture.format, "Backdrop Copy")),
            };
            let first = [0, 1].map(|axis| (start[axis] - self.origin[axis]) / self.texel as f32);
            let spread = if step == 1 { 0.0 } else { step as f32 / 4.0 };
            let [red, green, blue] = colors.unwrap_or_default();
            graph.add_generator(CopyPass {
                source: LayerIn::with_handle(self.texture),
                output,
                size,
                params: CopyParams {
                    place: [first[0], first[1], step as f32, spread],
                    size: [
                        self.size[0] as f32,
                        self.size[1] as f32,
                        f32::from(u8::from(colors.is_some())),
                        0.0,
                    ],
                    colors: [red, green, blue],
                },
                buffer: OutSlot::default(),
            });
            *self = Self {
                texture: output.handle()?,
                origin: start,
                size,
                texel: next,
            };
            colors = None;
            if self.texel >= texel {
                return Some(());
            }
        }
    }

    /// `radius` is in texels.
    fn blur(
        &mut self,
        graph: &mut FrameGraph,
        picture: &Picture,
        radius: f32,
        result: Option<RenderTargetOut>,
    ) -> Option<()> {
        let mut declare =
            |label| graph.declare_texture(picture_desc(self.size, picture.format, label));
        let between = declare("Backdrop Blur / Horizontal");
        let output = result.unwrap_or_else(|| declare("Backdrop Blur / Vertical"));
        let source = LayerIn::with_handle(self.texture);
        add_blur_generators(graph, radius, source, between, output);
        self.texture = output.handle()?;
        Some(())
    }
}

fn picture_desc(
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
    label: &str,
) -> TextureDesc {
    TextureDesc::new(width, height, format, wgpu::TextureDimension::D2).with_label(label)
}

#[derive(Clone, Copy)]
struct CopyParamsTag;

/// Fills `size` pixels of the output.
struct CopyPass {
    source: LayerIn,
    output: RenderTargetOut,
    size: [u32; 2],
    params: CopyParams,
    buffer: OutSlot<BufferResource, CopyParamsTag>,
}

/// `Copy` in the shader.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct CopyParams {
    place: [f32; 4],
    size: [f32; 4],
    colors: ColorMatrix,
}

impl GraphicsPass for CopyPass {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        builder.set_graphics_merge_policy(GraphicsPassMergePolicy::Mergeable);
        builder.order_by_declared_resources();
        if let Some(source) = self.source.handle().map(OutSlot::with_handle) {
            builder.read_texture(&mut self.source, &source);
        }
        self.buffer = builder.create_buffer(BufferDesc {
            size: size_of::<CopyParams>() as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::UNIFORM,
            label: Some("Backdrop Copy Params"),
        });
        builder.read_buffer(&self.buffer, BufferReadUsage::Uniform);
        builder.write_color(&self.output, GraphicsColorAttachmentOps::clear([0.0; 4]));
    }

    fn prepare(&mut self, ctx: &mut PrepareContext<'_, '_>) {
        if let Some(buffer) = self.buffer.handle() {
            let _ = ctx.upload_buffer(buffer, 0, bytemuck::bytes_of(&self.params));
        }
        // Requests the pipelines while others still prepare.
        if let Some(output) = self.output.handle()
            && let Some(format) = render_target_format(ctx, output)
        {
            with_resources(ctx, format, |_, _| ());
        }
    }

    fn execute(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        let resources = ctx.frame_resources();
        let source = self.source.handle();
        let source = source.and_then(|source| render_target_view(resources, source));
        let output = self.output.handle();
        let format = output.and_then(|output| render_target_format(resources, output));
        let buffer = self.buffer.handle();
        let buffer = buffer.and_then(|buffer| resources.acquire_buffer(buffer));
        let (Some(source), Some(format), Some(buffer)) = (source, format, buffer) else {
            return;
        };
        let ready = with_resources(resources, format, |resources, device| {
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Backdrop Copy"),
                layout: &resources.copy_layout,
                entries: &[
                    texture_entry(0, &source),
                    resources.sampler_entry(),
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: buffer.as_entire_binding(),
                    },
                ],
            });
            Some((resources.copy.try_get()?.clone(), group))
        });
        let Some((pipeline, group)) = ready.flatten() else {
            return;
        };
        let [width, height] = self.size;
        ctx.set_scissor_rect(0, 0, width, height);
        ctx.set_pipeline(&pipeline);
        ctx.set_bind_group(0, &group, &[]);
        ctx.draw(0..3, 0..1);
    }
}

/// `Shape` in the shader.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct ShapeParams {
    bounds: [f32; 4],
    target_size: [f32; 4],
    to_local: [[f32; 4]; 3],
    rect: [f32; 4],
    radii: [f32; 4],
    texels: [f32; 4],
    colors: ColorMatrix,
    to_above: [[f32; 4]; 3],
    opacity: [f32; 4],
    glass: [f32; 4],
    light: [f32; 4],
}

impl ShapeParams {
    fn new(backdrop: &DrawBackdrop, target: &DrawTarget) -> Self {
        let (width, height) = target.meta.physical_size;
        let [x, y] = backdrop.origin;
        let changes_colors = f32::from(u8::from(backdrop.colors.is_some()));
        let fade = backdrop.fade;
        let light = |glass: GlassLook| [glass.light[0], glass.light[1], 0.0, 0.0];
        let amounts = |glass: GlassLook| {
            let GlassLook {
                depth,
                refraction,
                dispersion,
                highlight,
                ..
            } = glass;
            [depth, refraction, dispersion, highlight]
        };
        Self {
            bounds: backdrop.bounds,
            target_size: [width as f32, height as f32, 0.0, 0.0],
            to_local: columns(backdrop.to_local),
            rect: backdrop.rect,
            radii: backdrop.radii,
            texels: [x, y, 1.0 / backdrop.texel, changes_colors],
            colors: backdrop.colors.unwrap_or_default(),
            to_above: columns(fade.map_or(Mat3::IDENTITY, |fade| fade.to_texels.as_mat3())),
            opacity: fade.map_or([0.0; 4], |fade| [fade.opacity, fade.total, 1.0, 0.0]),
            glass: backdrop.glass.map_or([0.0; 4], amounts),
            light: backdrop.glass.map_or([0.0; 4], light),
        }
    }
}

/// As a uniform holds them.
fn columns(matrix: Mat3) -> [[f32; 4]; 3] {
    matrix.to_cols_array_2d().map(|[x, y, z]| [x, y, z, 0.0])
}

/// A run of backdrops that is ready to record. `None` for one that is left
/// out.
pub(crate) struct PreparedBackdrops(Vec<Option<wgpu::BindGroup>>);

impl PreparedBackdrops {
    pub(crate) fn leave_out(&mut self, index: usize) {
        if let Some(group) = self.0.get_mut(index) {
            *group = None;
        }
    }

    /// How many of `count` could not be prepared.
    pub(crate) fn missing(&self, count: usize) -> usize {
        count - self.0.iter().flatten().count()
    }
}

pub(crate) fn prepare_backdrops(
    run: &[DrawBackdrop],
    target: &DrawTarget,
    ctx: &mut PrepareContext<'_, '_>,
) -> PreparedBackdrops {
    let prepare = |backdrop: &DrawBackdrop| {
        let source = render_target_view(ctx, backdrop.source)?;
        let above = match backdrop.fade {
            Some(fade) => render_target_view(ctx, fade.texture)?,
            // Not read, but something has to be there.
            None => source.clone(),
        };
        with_resources(ctx, target.format, |resources, device| {
            let params = create_transient_buffer(
                device,
                &wgpu::util::BufferInitDescriptor {
                    label: Some("Backdrop Params"),
                    contents: bytemuck::bytes_of(&ShapeParams::new(backdrop, target)),
                    usage: wgpu::BufferUsages::UNIFORM,
                },
            );
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Backdrop"),
                layout: &resources.shape_layout,
                entries: &[
                    texture_entry(0, &source),
                    resources.sampler_entry(),
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: params.as_entire_binding(),
                    },
                    texture_entry(3, &above),
                ],
            })
        })
    };
    PreparedBackdrops(run.iter().map(prepare).collect())
}

/// Returns false when something it draws with is missing.
pub(crate) fn execute_backdrops(
    run: &[DrawBackdrop],
    prepared: &PreparedBackdrops,
    target: &DrawTarget,
    ctx: &mut GraphicsCtx<'_, '_, '_, '_>,
) -> bool {
    let mut is_complete = true;
    for (backdrop, group) in run.iter().zip(&prepared.0) {
        let Some(group) = group else {
            continue;
        };
        let stencil = backdrop.pass_context.stencil_clip_id;
        let resources = ctx.frame_resources();
        let pipelines = with_resources(resources, target.format, |resources, _| {
            let shape = &resources.shapes[usize::from(stencil.is_some())];
            Some([
                shape.remove.try_get()?.clone(),
                shape.add.try_get()?.clone(),
            ])
        });
        let Some(pipelines) = pipelines.flatten() else {
            is_complete = false;
            continue;
        };
        let size = target.meta.physical_size;
        let [x, y, width, height] = resolve_graphics_pass_scissor_to_target_physical(
            target.scale,
            backdrop.pass_context.scissor_rect,
            None,
            target.meta.global_origin,
            size,
        )
        .unwrap_or([0, 0, size.0, size.1]);
        ctx.set_scissor_rect(x, y, width, height);
        ctx.set_stencil_reference(stencil.map_or(0, u32::from));
        for pipeline in &pipelines {
            ctx.set_pipeline(pipeline);
            ctx.set_bind_group(0, group, &[]);
            ctx.draw(0..4, 0..1);
        }
    }
    is_complete
}

struct BackdropResources {
    copy_layout: wgpu::BindGroupLayout,
    shape_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    copy: BackgroundPipeline,
    /// Without a stencil test, and with one.
    shapes: [ShapePipelines; 2],
}

struct ShapePipelines {
    remove: BackgroundPipeline,
    add: BackgroundPipeline,
}

impl BackdropResources {
    fn sampler_entry(&self) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::Sampler(&self.sampler),
        }
    }
}

fn texture_entry(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

crate::view::frame_graph::static_resource_cache! {
    fn with_backdrop_resources_cache -> ResourceCache<BackdropResources>
}

pub(super) fn release_scope(scope: u64) {
    with_backdrop_resources_cache(|cache| cache.clear_scope(scope));
}

/// Calls `use_them` with what draws into targets of `format`. `None` without a
/// device.
fn with_resources<R>(
    ctx: &mut impl FrameResourceContext,
    format: wgpu::TextureFormat,
    use_them: impl FnOnce(&BackdropResources, &wgpu::Device) -> R,
) -> Option<R> {
    let device = ctx.viewport().device().cloned()?;
    let scope = ctx.viewport().render_resource_scope_id();
    let key = pipeline_key(BACKDROP_RESOURCES, format, 1);
    Some(with_backdrop_resources_cache(|cache| {
        let create = || create_resources(&device, format);
        use_them(cache.get_or_insert_scoped_with(scope, key, create), &device)
    }))
}

fn create_resources(device: &wgpu::Device, format: wgpu::TextureFormat) -> BackdropResources {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Backdrop Shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../../shader/backdrop.wgsl").into()),
    });
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty,
        count: None,
    };
    let texture = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let entries = [
        entry(0, texture),
        entry(
            1,
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        ),
        entry(
            2,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        ),
        entry(3, texture),
    ];
    let layout = |label, entries| {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries,
        })
    };
    let copy_layout = layout("Backdrop Copy Layout", &entries[..3]);
    let shape_layout = layout("Backdrop Layout", &entries);
    let request = |kind: PipelineKind, layout: &wgpu::BindGroupLayout| {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Backdrop Pipeline Layout"),
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
        let shader = shader.clone();
        BackgroundPipeline::request(device, move |device| {
            create_pipeline(device, &layout, &shader, format, kind)
        })
    };
    let shape = |mode| ShapePipelines {
        remove: request(PipelineKind::Remove(mode), &shape_layout),
        add: request(PipelineKind::Add(mode), &shape_layout),
    };
    BackdropResources {
        copy: request(PipelineKind::Copy, &copy_layout),
        shapes: [
            shape(CompositeLayerStencilMode::Disabled),
            shape(CompositeLayerStencilMode::Test),
        ],
        sampler: device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Backdrop Sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        }),
        copy_layout,
        shape_layout,
    }
}

#[derive(Clone, Copy)]
enum PipelineKind {
    Copy,
    /// Takes what is there away.
    Remove(CompositeLayerStencilMode),
    Add(CompositeLayerStencilMode),
}

fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    kind: PipelineKind,
) -> wgpu::RenderPipeline {
    let blend = |src_factor, dst_factor| {
        let component = wgpu::BlendComponent {
            src_factor,
            dst_factor,
            operation: wgpu::BlendOperation::Add,
        };
        wgpu::BlendState {
            color: component,
            alpha: component,
        }
    };
    let (vertex, fragment, blend, mode) = match kind {
        PipelineKind::Copy => ("vs_copy", "fs_copy", None, None),
        PipelineKind::Remove(mode) => {
            let blend = blend(wgpu::BlendFactor::Zero, wgpu::BlendFactor::OneMinusSrcAlpha);
            ("vs_shape", "fs_remove", Some(blend), Some(mode))
        }
        PipelineKind::Add(mode) => {
            let blend = blend(wgpu::BlendFactor::One, wgpu::BlendFactor::One);
            ("vs_shape", "fs_add", Some(blend), Some(mode))
        }
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Backdrop Pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: if mode.is_some() {
                wgpu::PrimitiveTopology::TriangleStrip
            } else {
                wgpu::PrimitiveTopology::TriangleList
            },
            ..Default::default()
        },
        depth_stencil: mode.map(composite_layer_depth_stencil_state),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
