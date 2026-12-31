use crate::view::render_pass::GraphicsCtx;
use crate::view::render_pass::background_pipeline::BackgroundPipeline;
use crate::view::render_pass::render_target::{
    DrawTarget, GraphicsPassContext as RenderPassContext,
    resolve_graphics_pass_scissor_to_target_physical,
};
use crate::view::viewport::Viewport;
use parley::FontData as ParleyFontData;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use swash::FontRef as SwashFontRef;
use swash::scale::image::{Content as SwashRasterContent, Image as SwashRasterImage};
use swash::scale::{
    Render as SwashRender, ScaleContext as SwashScaleContext, Source, StrikeWith as SwashStrikeWith,
};
use swash::zeno::{
    Angle as SwashAngle, Format as SwashFormat, Transform as SwashTransform, Vector as SwashVector,
};
use wgpu::util::DeviceExt;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextPassPreparedParams {
    /// Says nothing about where the text is, so everything that keeps the
    /// text, in whichever space, shares it.
    pub(crate) staging_input: std::sync::Arc<TextPassPreparedStagingInput>,
    pub(crate) fragments: Vec<TextPassPreparedFragment>,
    pub(crate) scissor_rect: Option<[u32; 4]>,
    pub(crate) stencil_clip_id: Option<u8>,
}

impl TextPassPreparedParams {
    /// Whether it draws a color that sRGB does not have.
    pub(crate) fn exceeds_srgb(&self) -> bool {
        let staging = &self.staging_input;
        let glyphs = staging.glyphs.iter().map(|glyph| glyph.paint.color);
        let rules = staging.rules.iter().map(|rule| rule.paint.color);
        let fragments = self.fragments.iter().map(|fragment| fragment.color);
        (fragments.chain(rules).chain(glyphs)).any(crate::style::color::exceeds_srgb)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextPassPreparedFragment {
    pub(crate) origin: [f32; 2],
    pub(crate) size: [f32; 2],
    /// How far its glyphs may reach above, below and beside it. They are cut
    /// off there.
    pub(crate) overhang: [f32; 3],
    /// Multiplies the color of each glyph in it. A text of one color says it
    /// here and leaves its glyphs [`UNTINTED`], so they are the same in every
    /// color.
    pub(crate) color: [f32; 4],
}

impl TextPassPreparedFragment {
    /// The top left, from its origin, and the size of what its glyphs are cut
    /// off at, which is at least one pixel in size.
    pub(crate) fn glyph_area(&self) -> [[f32; 2]; 2] {
        let [above, below, beside] = self.overhang;
        let [width, height] = self.size.map(|side| side.max(1.0));
        [
            [-beside, -above],
            [beside + width + beside, above + height + below],
        ]
    }
}

/// The color that leaves what it multiplies as it is.
pub(crate) const UNTINTED: [f32; 4] = [1.0; 4];

/// Translations a pass applies to every fragment origin before drawing it,
/// one after another, so a prepared payload is drawn where its chunk lands
/// while the payload itself stays shared. Each step is a separate f32
/// addition, the arithmetic of `PreparedTextOp::translate`; nothing else in
/// the payload is positional on the way to the GPU (glyph instances are
/// local to their fragment).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TextOriginTranslation([Option<[f32; 2]>; 3]);

impl TextOriginTranslation {
    pub(crate) fn new(steps: [Option<[f32; 2]>; 3]) -> Self {
        Self(steps)
    }

    pub(crate) fn apply(self, origin: [f32; 2]) -> [f32; 2] {
        self.0.iter().flatten().fold(origin, |origin, delta| {
            [origin[0] + delta[0], origin[1] + delta[1]]
        })
    }
}

/// Texts drawn one after another into one target. Short neighbours that differ
/// in nothing but their glyphs share an instanced draw, which draws its
/// instances in order.
pub(crate) struct PreparedTexts {
    target: DrawTarget,
    renderer_key: TextRendererKey,
    screen_size: [f32; 2],
    draws: Vec<TextDraw>,
}

struct TextDraw {
    kind: AtlasKind,
    scissor_rect: [u32; 4],
    stencil_reference: u32,
    /// Dynamic offset of its uniform in the frame's text globals.
    uniform_offset: u32,
    glyphs: DrawnGlyphs,
}

enum DrawnGlyphs {
    /// Of the frame's glyphs, sampling the persistent atlas.
    Frame(std::ops::Range<u32>),
    Own(std::rc::Rc<OwnGlyphs>),
}

/// The glyphs of one text that sample one kind of atlas, numbering fragments
/// from the text's first.
#[derive(Clone)]
enum PreparedGlyphs {
    /// Copied into the frame's glyphs whenever they are drawn, so that they
    /// can share a draw.
    Short(std::rc::Rc<[TextGlyphInstance]>),
    Own(std::rc::Rc<OwnGlyphs>),
}

/// Copying more glyphs than this costs more than a draw of their own.
const MAX_SHORT_GLYPHS: usize = 128;

struct OwnGlyphs {
    vertex_buffer: wgpu::Buffer,
    instance_count: u32,
    /// Set when the persistent atlas overflowed this frame.
    atlas: Option<TransientAtlas>,
}

impl Drop for OwnGlyphs {
    fn drop(&mut self) {
        self.vertex_buffer.destroy();
    }
}

struct TransientAtlas {
    texture: wgpu::Texture,
    _view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

impl Drop for TransientAtlas {
    fn drop(&mut self) {
        self.texture.destroy();
    }
}

/// Shared cross-frame glyph atlas: glyphs are uploaded once (per raster
/// key) into a fixed-size texture; steady-state frames sample it with no
/// texture creation or pixel uploads at all.
struct PersistentAtlas {
    texture: wgpu::Texture,
    _view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    width: u32,
    height: u32,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    slots: FxHashMap<AtlasImageKey, PersistentAtlasSlot>,
    /// Set when an insert failed; the atlas resets at the next frame
    /// boundary (mid-frame resets would invalidate slots already baked
    /// into the instances of earlier texts).
    overflowed: bool,
}

#[derive(Clone, Copy)]
struct PersistentAtlasSlot {
    uv_min: [f32; 2],
    uv_max: [f32; 2],
}

const PERSISTENT_ATLAS_PADDING: u32 = 1;

impl PersistentAtlas {
    fn new(
        device: &wgpu::Device,
        atlas_layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        kind: AtlasKind,
    ) -> Self {
        let (width, height) = match kind {
            AtlasKind::Mask => (2048, 2048),
            AtlasKind::Color => (1024, 1024),
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(match kind {
                AtlasKind::Mask => "Text Persistent Mask Atlas",
                AtlasKind::Color => "Text Persistent Color Atlas",
            }),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: kind.format(),
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Text Persistent Atlas Bind Group"),
            layout: atlas_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        Self {
            texture,
            _view: view,
            bind_group,
            width,
            height,
            cursor_x: PERSISTENT_ATLAS_PADDING,
            cursor_y: PERSISTENT_ATLAS_PADDING,
            row_height: 0,
            slots: FxHashMap::default(),
            overflowed: false,
        }
    }

    fn reset(&mut self) {
        self.cursor_x = PERSISTENT_ATLAS_PADDING;
        self.cursor_y = PERSISTENT_ATLAS_PADDING;
        self.row_height = 0;
        self.slots.clear();
        self.overflowed = false;
    }

    /// Ensure `image` is resident and return its UVs. `None` means the
    /// atlas is full; the caller falls back to a transient atlas for this
    /// pass and the atlas resets next frame.
    fn ensure_slot(
        &mut self,
        queue: &wgpu::Queue,
        kind: AtlasKind,
        key: AtlasImageKey,
        image: &SwashRasterImage,
    ) -> Option<PersistentAtlasSlot> {
        if let Some(slot) = self.slots.get(&key) {
            return Some(*slot);
        }
        let w = image.placement.width.max(1);
        let h = image.placement.height.max(1);
        if self.cursor_x + w + PERSISTENT_ATLAS_PADDING > self.width {
            self.cursor_y += self.row_height + PERSISTENT_ATLAS_PADDING;
            self.cursor_x = PERSISTENT_ATLAS_PADDING;
            self.row_height = 0;
        }
        if self.cursor_y + h + PERSISTENT_ATLAS_PADDING > self.height
            || self.cursor_x + w + PERSISTENT_ATLAS_PADDING > self.width
        {
            self.overflowed = true;
            return None;
        }
        let dst_x = self.cursor_x;
        let dst_y = self.cursor_y;
        self.cursor_x += w + PERSISTENT_ATLAS_PADDING;
        self.row_height = self.row_height.max(h);

        // Convert this glyph alone through the shared copy helper and
        // upload just its region.
        let mut pixels = vec![0_u8; (w * h * kind.texel_bytes()) as usize];
        copy_glyph_to_atlas(kind, image, &mut pixels, w, 0, 0);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: dst_x,
                    y: dst_y,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * kind.texel_bytes()),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        if std::env::var_os("RFGUI_ATLAS_DEBUG").is_some() {
            eprintln!("[ATLASDBG] upload {}x{} at ({}, {})", w, h, dst_x, dst_y);
        }
        let slot = PersistentAtlasSlot {
            uv_min: [
                dst_x as f32 / self.width as f32,
                dst_y as f32 / self.height as f32,
            ],
            uv_max: [
                (dst_x + w) as f32 / self.width as f32,
                (dst_y + h) as f32 / self.height as f32,
            ],
        };
        self.slots.insert(key, slot);
        Some(slot)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct TextRendererKey {
    format: wgpu::TextureFormat,
    sample_count: u32,
    stencil_enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum AtlasKind {
    /// Coverage alone, which every channel of a glyph would repeat.
    Mask,
    Color,
}

impl AtlasKind {
    fn format(self) -> wgpu::TextureFormat {
        match self {
            Self::Mask => wgpu::TextureFormat::R8Unorm,
            // Color glyphs are sRGB, and blending is linear.
            Self::Color => wgpu::TextureFormat::Rgba8UnormSrgb,
        }
    }

    fn texel_bytes(self) -> u32 {
        match self {
            Self::Mask => 1,
            Self::Color => 4,
        }
    }
}

/// Each fills a 256-byte slot, the largest dynamic offset alignment a device
/// may require, so all draws of a frame share one uniform buffer and one bind
/// group.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct TextDrawUniform {
    screen_size: [f32; 2],
    /// The fragment, in the frame's fragment storage, that the glyphs number
    /// theirs from.
    fragment_base: u32,
    _pad: [u32; 61],
}

impl TextDrawUniform {
    pub(crate) fn new(screen_size: [f32; 2], fragment_base: u32) -> Self {
        Self {
            screen_size,
            fragment_base,
            _pad: [0; 61],
        }
    }
}

/// Bytes of [`TextDrawUniform`] the shader reads.
pub(crate) const TEXT_DRAW_UNIFORM_BINDING_SIZE: u64 = 16;
pub(crate) const TEXT_DRAW_BUFFER_INITIAL_CAPACITY: u64 =
    8 * std::mem::size_of::<TextDrawUniform>() as u64;
pub(crate) const TEXT_FRAGMENT_BUFFER_INITIAL_CAPACITY: u64 =
    256 * std::mem::size_of::<FragmentUniform>() as u64;
pub(crate) const TEXT_GLYPH_BUFFER_INITIAL_CAPACITY: u64 =
    1024 * std::mem::size_of::<TextGlyphInstance>() as u64;

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct FragmentUniform {
    origin: [f32; 2],
    clip_min: [f32; 2],
    clip_max: [f32; 2],
    _pad: [f32; 2],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct TextGlyphInstance {
    local_pos: [f32; 2],
    size: [f32; 2],
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    color: [f32; 4],
    opacity: f32,
    fragment_index: u32,
}

impl TextGlyphInstance {
    /// The glyph in a text whose fragments start at `first_fragment`.
    pub(crate) fn in_text_at(mut self, first_fragment: u32) -> Self {
        self.fragment_index += first_fragment;
        self
    }
}

/// What an atlas holds one image of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum AtlasImageKey {
    Glyph(TextRasterKey),
    /// Full coverage, which rules are drawn with.
    Solid,
}

struct PendingGlyphInstance {
    kind: AtlasKind,
    raster_key: Option<AtlasImageKey>,
    local_pos: [f32; 2],
    size: [f32; 2],
    image: std::sync::Arc<SwashRasterImage>,
    color: [f32; 4],
    opacity: f32,
    fragment_index: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextPassRasterGlyphInput {
    pub(crate) glyph_id: u32,
    pub(crate) font_size: f32,
    pub(crate) font_data: Option<ParleyFontData>,
    pub(crate) font_data_id: u64,
    pub(crate) font_index: u32,
    pub(crate) normalized_coords_hash: u64,
    /// What `normalized_coords_hash` is the hash of; `None` for a font at the
    /// defaults of its axes, or without any.
    pub(crate) normalized_coords: Option<std::sync::Arc<Vec<i16>>>,
    /// Degrees the glyph is slanted by.
    pub(crate) skew: i8,
}

/// A line under or through glyphs, drawn from `paint.local_pos` on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextPassRuleInput {
    pub(crate) size: [f32; 2],
    pub(crate) paint: TextPassGlyphPaintInput,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextPassGlyphPaintInput {
    pub(crate) local_pos: [f32; 2],
    pub(crate) color: [f32; 4],
    pub(crate) opacity: f32,
    pub(crate) fragment_index: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextPassPreparedStagingInput {
    pub(crate) scale_factor: f32,
    pub(crate) glyphs: Vec<TextPassPreparedStagingGlyphInput>,
    pub(crate) rules: Vec<TextPassRuleInput>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextPassPreparedStagingGlyphInput {
    pub(crate) raster: TextPassRasterGlyphInput,
    pub(crate) paint: TextPassGlyphPaintInput,
}

impl TextPassGlyphPaintInput {
    fn bits(&self) -> ([u32; 2], [u32; 4], u32, u32) {
        (
            self.local_pos.map(f32::to_bits),
            self.color.map(f32::to_bits),
            self.opacity.to_bits(),
            self.fragment_index,
        )
    }
}

impl TextPassRuleInput {
    /// Whether `other` draws the same bit for bit.
    fn is_drawn_as(&self, other: &Self) -> bool {
        self.size.map(f32::to_bits) == other.size.map(f32::to_bits)
            && self.paint.bits() == other.paint.bits()
    }
}

impl TextPassPreparedStagingGlyphInput {
    /// Whether `other` draws the same bit for bit.
    fn is_drawn_as(&self, other: &Self) -> bool {
        let raster = |raster: &TextPassRasterGlyphInput| {
            (
                raster.glyph_id,
                raster.font_size.to_bits(),
                raster.font_data_id,
                raster.font_index,
                raster.normalized_coords_hash,
                raster.skew,
            )
        };
        raster(&self.raster) == raster(&other.raster) && self.paint.bits() == other.paint.bits()
    }
}

impl TextPassPreparedStagingInput {
    /// Whether `other` draws the same glyphs bit for bit.
    pub(crate) fn is_drawn_as(&self, other: &Self) -> bool {
        self.scale_factor.to_bits() == other.scale_factor.to_bits()
            && self.glyphs.len() == other.glyphs.len()
            && self
                .glyphs
                .iter()
                .zip(&other.glyphs)
                .all(|(glyph, other)| glyph.is_drawn_as(other))
            && self.rules.len() == other.rules.len()
            && std::iter::zip(&self.rules, &other.rules)
                .all(|(rule, other)| rule.is_drawn_as(other))
    }
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextPassPreparedStagingProbe {
    pub(crate) scale_factor: f32,
    pub(crate) glyphs: Vec<TextPassPreparedStagingGlyph>,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextPassPreparedStagingGlyph {
    pub(crate) glyph_index: usize,
    pub(crate) raster_key: Option<TextRasterKey>,
    pub(crate) paint: TextPassGlyphPaintInput,
    pub(crate) instance_local_pos: [f32; 2],
    pub(crate) instance_size: [f32; 2],
    pub(crate) atlas_kind: TextPassPreparedStagingAtlasKind,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextPassPreparedStagingAtlasKind {
    Mask,
    Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TextRasterKey {
    font_blob_id: u64,
    font_index: u32,
    glyph_id: u32,
    font_size_bits: u32,
    scale_factor_bits: u32,
    normalized_coords_hash: u64,
    skew: i8,
}

pub(crate) struct CachedRasterImage {
    image: std::sync::Arc<SwashRasterImage>,
    last_used_frame: u64,
}

/// The pipelines that draw text on one device, and what they bind.
#[derive(Default)]
pub(crate) struct TextPipelines {
    globals_layout: Option<wgpu::BindGroupLayout>,
    atlas_layout: Option<wgpu::BindGroupLayout>,
    sampler: Option<wgpu::Sampler>,
    built: FxHashMap<(TextRendererKey, AtlasKind), BackgroundPipeline>,
}

#[derive(Default)]
struct TextResources {
    pipelines: TextPipelines,
    raster_cache: FxHashMap<TextRasterKey, CachedRasterImage>,
    persistent_atlases: FxHashMap<AtlasKind, PersistentAtlas>,
    /// Cross-frame instance cache keyed by glyph content (raster keys,
    /// colors, local positions). Pure moves and scrolls keep the instances
    /// identical (the shader adds the per-fragment origin), so prepare
    /// reuses them and only rebuilds fragment uniforms.
    glyph_cache: FxHashMap<u64, CachedTextGlyphs>,
    /// Weak ownership ties validation/hash to immutable prepared input. The
    /// allocation cannot be edited or reused while its weak identity survives.
    input_cache: FxHashMap<usize, CachedTextInput>,
    frame_epoch: u64,
    scale_context: SwashScaleContext,
}

struct CachedTextGlyphs {
    glyphs: TextGlyphs,
    last_used_frame: u64,
}

/// A text's glyphs by the atlas they sample, in drawing order. Both `None`
/// when nothing of it is visible, such as when it is all spaces.
#[derive(Clone)]
struct TextGlyphs {
    mask: Option<PreparedGlyphs>,
    color: Option<PreparedGlyphs>,
}

const MAX_TEXT_INPUT_CACHE_ENTRIES: usize = 4096;
const MAX_TEXT_INPUT_UNUSED_FRAMES: u64 = 120;

struct CachedTextInput {
    input: std::sync::Weak<TextPassPreparedStagingInput>,
    fragment_count: usize,
    glyph_hash: Option<u64>,
    last_used_frame: u64,
}

thread_local! {
    static TEXT_RESOURCES: RefCell<FxHashMap<u64, TextResources>> = RefCell::new(FxHashMap::default());
}

fn with_text_resources<R>(scope: u64, f: impl FnOnce(&mut TextResources) -> R) -> R {
    TEXT_RESOURCES.with(|slot| f(slot.borrow_mut().entry(scope).or_default()))
}

impl PreparedTexts {
    pub(crate) fn new(target: &DrawTarget) -> Self {
        let (width, height) = target.meta.physical_size;
        Self {
            target: *target,
            renderer_key: TextRendererKey {
                format: target.format,
                sample_count: target.sample_count,
                stencil_enabled: target.depth_stencil,
            },
            screen_size: [width.max(1) as f32, height.max(1) as f32],
            draws: Vec::new(),
        }
    }

    /// Adds a text drawn after the ones before it. Returns false when it
    /// cannot be drawn. A text without visible glyphs is no failure.
    pub(crate) fn push(
        &mut self,
        params: &TextPassPreparedParams,
        origin_translation: TextOriginTranslation,
        pass_context: RenderPassContext,
        viewport: &mut Viewport,
    ) -> bool {
        if params.staging_input.glyphs.is_empty() {
            return true;
        }
        let scale_factor = self.target.scale.max(0.0001);
        let scope = viewport.render_resource_scope_id();
        let glyphs = with_text_resources(scope, |resources| {
            resources.glyphs_of(params, scale_factor, self.renderer_key, viewport)
        });
        let Some(TextGlyphs { mask, color }) = glyphs else {
            return false;
        };
        if mask.is_none() && color.is_none() {
            return true;
        }

        let target = &self.target.meta;
        let target_origin = target.global_origin;
        let (pass_scissor, explicit_logical_scissor) = if params.scissor_rect.is_some() {
            (None, params.scissor_rect)
        } else {
            (pass_context.scissor_rect, None)
        };
        let scissor_rect = resolve_graphics_pass_scissor_to_target_physical(
            scale_factor,
            pass_scissor,
            explicit_logical_scissor,
            target_origin,
            target.physical_size,
        )
        .unwrap_or([0, 0, target.physical_size.0, target.physical_size.1]);
        let stencil_clip_id = params.stencil_clip_id.or(pass_context.stencil_clip_id);

        let fragments = params.fragments.iter().map(|fragment| {
            let fragment_origin = origin_translation.apply(fragment.origin);
            let origin = [
                fragment_origin[0] * scale_factor - target_origin.0 as f32
                    + target.logical_origin.0 as f32,
                fragment_origin[1] * scale_factor - target_origin.1 as f32
                    + target.logical_origin.1 as f32,
            ];
            let [offset, size] = fragment.glyph_area();
            let clip_min = [
                origin[0] + offset[0] * scale_factor,
                origin[1] + offset[1] * scale_factor,
            ];
            FragmentUniform {
                origin,
                clip_min,
                clip_max: [
                    clip_min[0] + size[0] * scale_factor,
                    clip_min[1] + size[1] * scale_factor,
                ],
                _pad: [0.0, 0.0],
                color: fragment.color,
            }
        });
        let Some(first_fragment) = viewport.push_text_fragments(fragments) else {
            return false;
        };
        for (kind, glyphs) in [(AtlasKind::Mask, mask), (AtlasKind::Color, color)] {
            let Some(glyphs) = glyphs else { continue };
            let (fragment_base, glyphs) = match glyphs {
                PreparedGlyphs::Short(glyphs) => {
                    let glyphs = glyphs.iter();
                    let glyphs = glyphs.map(|glyph| glyph.in_text_at(first_fragment));
                    let Some(instances) = viewport.push_text_glyphs(glyphs) else {
                        return false;
                    };
                    (0, DrawnGlyphs::Frame(instances))
                }
                PreparedGlyphs::Own(glyphs) => (first_fragment, DrawnGlyphs::Own(glyphs)),
            };
            let uniform = TextDrawUniform::new(self.screen_size, fragment_base);
            let Some(uniform_offset) = viewport.push_text_draw(uniform) else {
                return false;
            };
            self.add(TextDraw {
                kind,
                scissor_rect,
                stencil_reference: u32::from(stencil_clip_id.unwrap_or(0)),
                uniform_offset,
                glyphs,
            });
        }
        true
    }

    fn add(&mut self, draw: TextDraw) {
        if let Some(last) = self.draws.last_mut()
            && let DrawnGlyphs::Frame(open) = &mut last.glyphs
            && let DrawnGlyphs::Frame(next) = &draw.glyphs
            && last.kind == draw.kind
            && last.scissor_rect == draw.scissor_rect
            && last.stencil_reference == draw.stencil_reference
            && last.uniform_offset == draw.uniform_offset
            && open.end == next.start
        {
            open.end = next.end;
        } else {
            self.draws.push(draw);
        }
    }

    /// Records the draws. Returns false when one of them is missing what it
    /// draws with.
    pub(crate) fn draw(&self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) -> bool {
        if self.draws.is_empty() {
            return true;
        }
        with_text_resources(ctx.viewport().render_resource_scope_id(), |resources| {
            // Resolved at record time: a later flush in the same frame may
            // have replaced a buffer since the texts were prepared.
            let Some(globals) = resources
                .pipelines
                .globals_layout
                .as_ref()
                .and_then(|layout| ctx.viewport().text_globals_bind_group(layout))
            else {
                return false;
            };
            let frame_glyphs = ctx.viewport().text_glyph_buffer();
            let mut complete = true;
            for draw in &self.draws {
                let persistent = resources.persistent_atlases.get(&draw.kind);
                let persistent = persistent.map(|atlas| &atlas.bind_group);
                let (buffer, instances, atlas) = match &draw.glyphs {
                    DrawnGlyphs::Frame(instances) => {
                        (frame_glyphs.as_ref(), instances.clone(), persistent)
                    }
                    DrawnGlyphs::Own(glyphs) => {
                        let own = glyphs.atlas.as_ref().map(|atlas| &atlas.bind_group);
                        let instances = 0..glyphs.instance_count;
                        (Some(&glyphs.vertex_buffer), instances, own.or(persistent))
                    }
                };
                // Waits here, on first use, for a pipeline still building.
                let pipeline = resources
                    .pipelines
                    .built
                    .get(&(self.renderer_key, draw.kind));
                let pipeline = pipeline.and_then(BackgroundPipeline::try_get);
                let (Some(buffer), Some(atlas), Some(pipeline)) = (buffer, atlas, pipeline) else {
                    complete = false;
                    continue;
                };
                // Scissor and stencil reference are left from whatever was
                // drawn before, so texts without a clip set them too.
                let [x, y, width, height] = draw.scissor_rect;
                ctx.set_scissor_rect(x, y, width, height);
                ctx.set_stencil_reference(draw.stencil_reference);
                ctx.set_pipeline(pipeline);
                ctx.set_bind_group(0, &globals, &[draw.uniform_offset]);
                ctx.set_bind_group(1, atlas, &[]);
                ctx.set_vertex_buffer(0, buffer.slice(..));
                ctx.draw(0..6, instances);
            }
            complete
        })
    }
}

fn prepared_text_raster_sources_are_valid(params: &TextPassPreparedParams) -> bool {
    let mut observed = 0;
    // A face's glyph count is a pure function of its font blob and index (the
    // raster key check below binds both to the glyph). Building swash metrics
    // parses font tables, so do it once per face in this payload, not per glyph.
    let mut glyph_counts: Vec<((u64, u32), u32)> = Vec::new();
    let valid = params.staging_input.glyphs.iter().all(|glyph| {
        observed += 1;
        if glyph.paint.fragment_index >= params.fragments.len() as u32
            || !glyph.raster.font_size.is_finite()
            || glyph.raster.font_size <= 0.0
            || text_raster_key_for_raster_input(&glyph.raster, 1.0).is_none()
        {
            return false;
        }
        let face = (glyph.raster.font_data_id, glyph.raster.font_index);
        let glyph_count = match glyph_counts.iter().find(|(key, _)| *key == face) {
            Some(&(_, count)) => Some(count),
            None => {
                let count = glyph
                    .raster
                    .font_data
                    .as_ref()
                    .and_then(swash_font_ref)
                    .map(|font| u32::from(font.glyph_metrics(&[]).glyph_count()));
                if let Some(count) = count {
                    glyph_counts.push((face, count));
                }
                count
            }
        };
        glyph_count.is_some_and(|count| glyph.raster.glyph_id < count)
    });
    crate::ui::work_profile::count(|p| p.text_input_glyph_observations += observed);
    let mut rules = params.staging_input.rules.iter();
    valid && rules.all(|rule| (rule.paint.fragment_index as usize) < params.fragments.len())
}

#[cfg(test)]
mod empty_preparation_tests;

/// Vertex data contains local positions; the shader performs origin-dependent
/// snapping. Target origins and clips therefore remain live uniforms.
fn text_glyph_cache_key(glyph_hash: u64, fragment_count: usize, scale_factor: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = rustc_hash::FxHasher::default();
    scale_factor.to_bits().hash(&mut hasher);
    fragment_count.hash(&mut hasher);
    glyph_hash.hash(&mut hasher);
    hasher.finish()
}

fn text_glyph_hash(input: &TextPassPreparedStagingInput) -> u64 {
    crate::ui::work_profile::count(|p| p.text_input_glyph_observations += input.glyphs.len());
    use std::hash::{Hash, Hasher};
    let mut hasher = rustc_hash::FxHasher::default();
    input.glyphs.len().hash(&mut hasher);
    for glyph in input.glyphs.iter() {
        glyph.raster.font_data_id.hash(&mut hasher);
        glyph.raster.font_index.hash(&mut hasher);
        glyph.raster.glyph_id.hash(&mut hasher);
        glyph.raster.font_size.to_bits().hash(&mut hasher);
        glyph.raster.normalized_coords_hash.hash(&mut hasher);
        glyph.raster.skew.hash(&mut hasher);
        glyph.paint.bits().hash(&mut hasher);
    }
    for rule in &input.rules {
        rule.size.map(f32::to_bits).hash(&mut hasher);
        rule.paint.bits().hash(&mut hasher);
    }
    hasher.finish()
}

/// An image of full coverage. Only its middle is sampled, away from whatever
/// is next to it in the atlas.
fn solid_image() -> std::sync::Arc<SwashRasterImage> {
    const SIDE: u32 = 3;
    let mut image = SwashRasterImage::new();
    image.content = SwashRasterContent::Mask;
    image.placement.width = SIDE;
    image.placement.height = SIDE;
    image.data = vec![u8::MAX; (SIDE * SIDE) as usize];
    std::sync::Arc::new(image)
}

/// A rule in whole pixels, at least one of them high.
fn pending_rule(
    rule: &TextPassRuleInput,
    solid: &std::sync::Arc<SwashRasterImage>,
    scale_factor: f32,
) -> PendingGlyphInstance {
    let [width, height] = rule.size.map(|side| side * scale_factor);
    PendingGlyphInstance {
        kind: AtlasKind::Mask,
        raster_key: Some(AtlasImageKey::Solid),
        local_pos: rule.paint.local_pos.map(|value| value * scale_factor),
        size: [width.ceil().max(1.0), height.round().max(1.0)],
        image: solid.clone(),
        color: rule.paint.color,
        opacity: rule.paint.opacity,
        fragment_index: rule.paint.fragment_index,
    }
}

impl PendingGlyphInstance {
    /// This drawn with the image an atlas holds between `uv_min` and
    /// `uv_max`.
    fn instance(&self, uv_min: [f32; 2], uv_max: [f32; 2]) -> TextGlyphInstance {
        let [uv_min, uv_max] = if self.raster_key == Some(AtlasImageKey::Solid) {
            let middle = [0, 1].map(|axis| (uv_min[axis] + uv_max[axis]) * 0.5);
            [middle; 2]
        } else {
            [uv_min, uv_max]
        };
        TextGlyphInstance {
            local_pos: self.local_pos,
            size: self.size,
            uv_min,
            uv_max,
            color: self.color,
            opacity: self.opacity,
            fragment_index: self.fragment_index,
        }
    }
}

fn collect_prepared_staging_glyphs(
    scale_context: &mut SwashScaleContext,
    raster_cache: &mut FxHashMap<TextRasterKey, CachedRasterImage>,
    frame_epoch: u64,
    input: &TextPassPreparedStagingInput,
    scale_factor: f32,
) -> Vec<PendingGlyphInstance> {
    let mut out = Vec::with_capacity(input.rules.len() + input.glyphs.len());
    if !input.rules.is_empty() {
        let solid = solid_image();
        let rules = input.rules.iter();
        out.extend(rules.map(|rule| pending_rule(rule, &solid, scale_factor)));
    }
    for glyph in input.glyphs.iter() {
        let Some(image) = rasterize_text_pass_glyph_input(
            scale_context,
            raster_cache,
            frame_epoch,
            &glyph.raster,
            scale_factor,
        ) else {
            continue;
        };
        let width = image.placement.width.max(1) as f32;
        let height = image.placement.height.max(1) as f32;
        if width <= 0.0 || height <= 0.0 || image.data.is_empty() {
            continue;
        }
        let kind = match image.content {
            SwashRasterContent::Color => AtlasKind::Color,
            SwashRasterContent::Mask | SwashRasterContent::SubpixelMask => AtlasKind::Mask,
        };
        // Pixel snapping happens in the vertex shader (floor of origin +
        // local_pos), keeping instance data origin-independent so the
        // cross-frame draw cache hits on scrolls and moves.
        let local_pos = [
            glyph.paint.local_pos[0] * scale_factor + image.placement.left as f32,
            glyph.paint.local_pos[1] * scale_factor - image.placement.top as f32,
        ];
        out.push(PendingGlyphInstance {
            kind,
            raster_key: text_raster_key_for_raster_input(&glyph.raster, scale_factor)
                .map(AtlasImageKey::Glyph),
            local_pos,
            size: [width, height],
            image,
            color: glyph.paint.color,
            opacity: glyph.paint.opacity,
            fragment_index: glyph.paint.fragment_index,
        });
    }
    out
}

#[cfg(test)]
pub(crate) fn build_text_pass_prepared_staging_probe(
    input: &TextPassPreparedStagingInput,
    origin: [f32; 2],
) -> TextPassPreparedStagingProbe {
    let scale_factor = input.scale_factor.max(0.0001);
    let glyphs = with_text_resources(0, |resources| {
        let frame_epoch = resources.frame_epoch;
        let TextResources {
            scale_context,
            raster_cache,
            ..
        } = &mut *resources;
        input
            .glyphs
            .iter()
            .enumerate()
            .filter_map(|(glyph_index, glyph)| {
                let image = rasterize_text_pass_glyph_input(
                    scale_context,
                    raster_cache,
                    frame_epoch,
                    &glyph.raster,
                    scale_factor,
                )?;
                let width = image.placement.width.max(1) as f32;
                let height = image.placement.height.max(1) as f32;
                if width <= 0.0 || height <= 0.0 || image.data.is_empty() {
                    return None;
                }
                let atlas_kind = match image.content {
                    SwashRasterContent::Color => TextPassPreparedStagingAtlasKind::Color,
                    SwashRasterContent::Mask | SwashRasterContent::SubpixelMask => {
                        TextPassPreparedStagingAtlasKind::Mask
                    }
                };
                let fragment_origin = origin.map(|value| value * scale_factor);
                let local_pos = snap_text_local_pos(
                    fragment_origin,
                    [
                        glyph.paint.local_pos[0] * scale_factor + image.placement.left as f32,
                        glyph.paint.local_pos[1] * scale_factor - image.placement.top as f32,
                    ],
                );
                Some(TextPassPreparedStagingGlyph {
                    glyph_index,
                    raster_key: text_raster_key_for_raster_input(&glyph.raster, scale_factor),
                    paint: glyph.paint,
                    instance_local_pos: local_pos,
                    instance_size: [width, height],
                    atlas_kind,
                })
            })
            .collect()
    });

    TextPassPreparedStagingProbe {
        scale_factor,
        glyphs,
    }
}

#[cfg(test)]
fn snap_text_local_pos(fragment_origin: [f32; 2], local_pos: [f32; 2]) -> [f32; 2] {
    [
        text_render_snap(fragment_origin[0] + local_pos[0]) - fragment_origin[0],
        text_render_snap(fragment_origin[1] + local_pos[1]) - fragment_origin[1],
    ]
}

/// Mirrors `TEXT_SNAP_TOLERANCE` in text.wgsl.
#[cfg(test)]
const TEXT_SNAP_TOLERANCE: f32 = 1.0 / 64.0;

/// The vertex shader's glyph snap: down to the pixel grid, with values just
/// below a boundary snapped up to it.
#[cfg(test)]
fn text_render_snap(value: f32) -> f32 {
    (value + TEXT_SNAP_TOLERANCE).floor()
}

pub(crate) fn rasterize_text_pass_glyph_input(
    scale_context: &mut SwashScaleContext,
    raster_cache: &mut FxHashMap<TextRasterKey, CachedRasterImage>,
    frame_epoch: u64,
    glyph: &TextPassRasterGlyphInput,
    scale_factor: f32,
) -> Option<std::sync::Arc<SwashRasterImage>> {
    let font_data = glyph.font_data.as_ref()?;
    let key = text_raster_key_for_raster_input(glyph, scale_factor)?;
    if let Some(entry) = raster_cache.get_mut(&key) {
        entry.last_used_frame = frame_epoch;
        return Some(entry.image.clone());
    }

    let font_ref = swash_font_ref(font_data)?;
    let mut scaler = scale_context
        .builder(font_ref)
        .size((glyph.font_size * scale_factor).max(1.0))
        .hint(false)
        .normalized_coords(
            glyph
                .normalized_coords
                .iter()
                .flat_map(|coords| coords.iter()),
        )
        .build();
    let sources = [
        Source::ColorBitmap(SwashStrikeWith::BestFit),
        Source::ColorOutline(0),
        Source::Bitmap(SwashStrikeWith::BestFit),
        Source::Outline,
    ];
    let mut image = SwashRasterImage::new();
    let rendered = SwashRender::new(&sources)
        .format(SwashFormat::Alpha)
        .offset(SwashVector::new(0.0, 0.0))
        .transform((glyph.skew != 0).then(|| {
            SwashTransform::skew(
                SwashAngle::from_degrees(f32::from(glyph.skew)),
                SwashAngle::ZERO,
            )
        }))
        .render_into(&mut scaler, glyph.glyph_id as u16, &mut image);
    if !rendered {
        return None;
    }
    let image = std::sync::Arc::new(image);
    raster_cache.insert(
        key,
        CachedRasterImage {
            image: image.clone(),
            last_used_frame: frame_epoch,
        },
    );
    Some(image)
}

pub(crate) fn text_raster_key_for_raster_input(
    glyph: &TextPassRasterGlyphInput,
    scale_factor: f32,
) -> Option<TextRasterKey> {
    let font_data = glyph.font_data.as_ref()?;
    if font_data.data.id() != glyph.font_data_id || font_data.index != glyph.font_index {
        return None;
    }
    Some(text_raster_key_from_parts(
        glyph.font_data_id,
        glyph.font_index,
        glyph.glyph_id,
        glyph.font_size,
        scale_factor,
        glyph.normalized_coords_hash,
        glyph.skew,
    ))
}

fn text_raster_key_from_parts(
    font_blob_id: u64,
    font_index: u32,
    glyph_id: u32,
    font_size: f32,
    scale_factor: f32,
    normalized_coords_hash: u64,
    skew: i8,
) -> TextRasterKey {
    TextRasterKey {
        font_blob_id,
        font_index,
        glyph_id,
        font_size_bits: font_size.to_bits(),
        scale_factor_bits: scale_factor.to_bits(),
        normalized_coords_hash,
        skew,
    }
}

fn swash_font_ref(font_data: &ParleyFontData) -> Option<SwashFontRef<'_>> {
    SwashFontRef::from_index(font_data.data.data(), font_data.index as usize)
}

fn build_prepared_glyphs(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    resources: &mut TextResources,
    atlas_kind: AtlasKind,
    pending: &[PendingGlyphInstance],
) -> Option<PreparedGlyphs> {
    let glyphs = pending.iter().filter(|glyph| glyph.kind == atlas_kind);
    let glyphs = glyphs.collect::<Vec<_>>();
    if glyphs.is_empty() {
        return None;
    }
    let persistent =
        build_persistent_atlas_instances(device, queue, resources, atlas_kind, &glyphs);
    let (instances, atlas) = match persistent {
        Some(instances) if instances.len() <= MAX_SHORT_GLYPHS => {
            return Some(PreparedGlyphs::Short(instances.into()));
        }
        Some(instances) => (instances, None),
        None => {
            let (instances, atlas) =
                build_transient_atlas(device, queue, resources, atlas_kind, &glyphs);
            (instances, Some(atlas))
        }
    };
    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Text Own Glyph Instance Buffer"),
        contents: bytemuck::cast_slice(&instances),
        usage: wgpu::BufferUsages::VERTEX,
    });
    Some(PreparedGlyphs::Own(std::rc::Rc::new(OwnGlyphs {
        vertex_buffer,
        instance_count: instances.len() as u32,
        atlas,
    })))
}

/// Try to serve every glyph from the persistent atlas. Returns `None` when
/// the atlas overflowed (or a glyph has no stable raster key); the caller
/// then falls back to a transient per-text atlas and the persistent atlas
/// resets at the next frame boundary.
fn build_persistent_atlas_instances(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    resources: &mut TextResources,
    atlas_kind: AtlasKind,
    glyphs: &[&PendingGlyphInstance],
) -> Option<Vec<TextGlyphInstance>> {
    resources.pipelines.ensure_common(device);
    if !resources.persistent_atlases.contains_key(&atlas_kind) {
        let atlas_layout = resources
            .pipelines
            .atlas_layout
            .as_ref()
            .expect("atlas bind group layout initialized");
        let sampler = resources
            .pipelines
            .sampler
            .as_ref()
            .expect("sampler initialized");
        let atlas = PersistentAtlas::new(device, atlas_layout, sampler, atlas_kind);
        resources.persistent_atlases.insert(atlas_kind, atlas);
    }
    let atlas = resources
        .persistent_atlases
        .get_mut(&atlas_kind)
        .expect("persistent atlas initialized");
    if atlas.overflowed {
        return None;
    }
    let mut instances = Vec::with_capacity(glyphs.len());
    for glyph in glyphs {
        let slot = glyph
            .raster_key
            .and_then(|key| atlas.ensure_slot(queue, atlas_kind, key, &glyph.image))?;
        instances.push(glyph.instance(slot.uv_min, slot.uv_max));
    }
    Some(instances)
}

fn build_transient_atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    resources: &mut TextResources,
    atlas_kind: AtlasKind,
    glyphs: &[&PendingGlyphInstance],
) -> (Vec<TextGlyphInstance>, TransientAtlas) {
    let atlas = pack_atlas(atlas_kind, glyphs);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(match atlas_kind {
            AtlasKind::Mask => "Text Mask Atlas",
            AtlasKind::Color => "Text Color Atlas",
        }),
        size: wgpu::Extent3d {
            width: atlas.width,
            height: atlas.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: atlas_kind.format(),
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        atlas.pixels.as_slice(),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(atlas.width.saturating_mul(atlas_kind.texel_bytes())),
            rows_per_image: Some(atlas.height),
        },
        wgpu::Extent3d {
            width: atlas.width,
            height: atlas.height,
            depth_or_array_layers: 1,
        },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let atlas_layout = resources
        .pipelines
        .atlas_layout
        .as_ref()
        .expect("atlas bind group layout initialized");
    let sampler = resources
        .pipelines
        .sampler
        .as_ref()
        .expect("sampler initialized");
    let atlas_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Text Atlas Bind Group"),
        layout: atlas_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    });
    let transient = TransientAtlas {
        texture,
        _view: view,
        bind_group: atlas_bind_group,
    };
    (atlas.instances, transient)
}

struct PackedAtlas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    instances: Vec<TextGlyphInstance>,
}

fn pack_atlas(atlas_kind: AtlasKind, glyphs: &[&PendingGlyphInstance]) -> PackedAtlas {
    const PADDING: u32 = 1;
    const MAX_WIDTH: u32 = 2048;

    // Repeated glyphs share one raster image (Arc from the raster cache);
    // pack each unique image once and point every instance's UVs at the
    // shared slot instead of re-copying the bitmap per instance.
    let mut slot_for_image: FxHashMap<*const SwashRasterImage, usize> = FxHashMap::default();
    let mut unique_images: Vec<&std::sync::Arc<SwashRasterImage>> = Vec::new();
    let mut slot_index_per_glyph = Vec::with_capacity(glyphs.len());
    for glyph in glyphs {
        let key = std::sync::Arc::as_ptr(&glyph.image);
        let slot = *slot_for_image.entry(key).or_insert_with(|| {
            unique_images.push(&glyph.image);
            unique_images.len() - 1
        });
        slot_index_per_glyph.push(slot);
    }

    let mut x = PADDING;
    let mut y = PADDING;
    let mut row_height = 0;
    let mut placements = Vec::with_capacity(unique_images.len());
    let mut atlas_width = PADDING;
    for image in &unique_images {
        let w = image.placement.width.max(1);
        let h = image.placement.height.max(1);
        if x + w + PADDING > MAX_WIDTH && x > PADDING {
            y += row_height + PADDING;
            x = PADDING;
            row_height = 0;
        }
        placements.push((x, y, w, h));
        atlas_width = atlas_width.max(x + w + PADDING);
        x += w + PADDING;
        row_height = row_height.max(h);
    }
    let atlas_height = (y + row_height + PADDING).max(1);
    let atlas_width = atlas_width.max(1);
    let texel_bytes = atlas_kind.texel_bytes() as usize;
    let mut pixels = vec![0_u8; atlas_width as usize * atlas_height as usize * texel_bytes];

    for (image, &(dst_x, dst_y, _, _)) in unique_images.iter().zip(placements.iter()) {
        copy_glyph_to_atlas(atlas_kind, image, &mut pixels, atlas_width, dst_x, dst_y);
    }

    let mut instances = Vec::with_capacity(glyphs.len());
    for (glyph, &slot) in glyphs.iter().zip(slot_index_per_glyph.iter()) {
        let (dst_x, dst_y, width, height) = placements[slot];
        let uv_min = [
            dst_x as f32 / atlas_width as f32,
            dst_y as f32 / atlas_height as f32,
        ];
        let uv_max = [
            (dst_x + width) as f32 / atlas_width as f32,
            (dst_y + height) as f32 / atlas_height as f32,
        ];
        instances.push(glyph.instance(uv_min, uv_max));
    }

    PackedAtlas {
        width: atlas_width,
        height: atlas_height,
        pixels,
        instances,
    }
}

fn copy_glyph_to_atlas(
    atlas_kind: AtlasKind,
    image: &SwashRasterImage,
    pixels: &mut [u8],
    atlas_width: u32,
    dst_x: u32,
    dst_y: u32,
) {
    let width = image.placement.width;
    let height = image.placement.height;
    let texel_bytes = atlas_kind.texel_bytes() as usize;
    for row in 0..height {
        for col in 0..width {
            let dst = ((dst_y + row) * atlas_width + dst_x + col) as usize * texel_bytes;
            let Some(texel) = pixels.get_mut(dst..dst + texel_bytes) else {
                continue;
            };
            let index = (row * width + col) as usize;
            match (atlas_kind, image.content) {
                (AtlasKind::Color, SwashRasterContent::Color) => {
                    if let Some(color) = image.data.get(index * 4..index * 4 + 4) {
                        texel.copy_from_slice(color);
                    }
                }
                (_, SwashRasterContent::Mask) => {
                    if let Some(&coverage) = image.data.get(index) {
                        texel.fill(coverage);
                    }
                }
                (_, SwashRasterContent::SubpixelMask) => {
                    if let Some(&[r, g, b, a]) = image.data.get(index * 4..index * 4 + 4) {
                        let coverage = r.max(g).max(b);
                        texel.fill(coverage);
                        if let [_, _, _, alpha] = texel {
                            *alpha = a.max(coverage);
                        }
                    }
                }
                (AtlasKind::Mask, SwashRasterContent::Color) => {}
            }
        }
    }
}

impl TextResources {
    /// The glyphs of a text as this target draws them. `None` when its font or
    /// the device is missing.
    fn glyphs_of(
        &mut self,
        params: &TextPassPreparedParams,
        scale_factor: f32,
        renderer_key: TextRendererKey,
        viewport: &Viewport,
    ) -> Option<TextGlyphs> {
        let glyph_hash = self.input_glyph_hash(params)?;
        let (device, queue) = (viewport.device()?, viewport.queue()?);
        self.pipelines
            .ensure_pipeline(device, renderer_key, AtlasKind::Mask);
        self.pipelines
            .ensure_pipeline(device, renderer_key, AtlasKind::Color);
        // Instances do not depend on where the text is, so scrolls and moves
        // find the ones of the frame before.
        let key = text_glyph_cache_key(glyph_hash, params.fragments.len(), scale_factor);
        if let Some(entry) = self.glyph_cache.get_mut(&key) {
            entry.last_used_frame = self.frame_epoch;
            return Some(entry.glyphs.clone());
        }
        let pending = collect_prepared_staging_glyphs(
            &mut self.scale_context,
            &mut self.raster_cache,
            self.frame_epoch,
            &params.staging_input,
            scale_factor,
        );
        let glyphs = TextGlyphs {
            mask: build_prepared_glyphs(device, queue, self, AtlasKind::Mask, &pending),
            color: build_prepared_glyphs(device, queue, self, AtlasKind::Color, &pending),
        };
        // An atlas of its own is dropped with the frame. The persistent one
        // resets at the next frame boundary.
        if !glyphs.iter().any(PreparedGlyphs::has_own_atlas) {
            let entry = CachedTextGlyphs {
                glyphs: glyphs.clone(),
                last_used_frame: self.frame_epoch,
            };
            self.glyph_cache.insert(key, entry);
        }
        Some(glyphs)
    }

    fn input_glyph_hash(&mut self, params: &TextPassPreparedParams) -> Option<u64> {
        let input = &params.staging_input;
        let key = std::sync::Arc::as_ptr(input) as usize;
        if let Some(entry) = self.input_cache.get_mut(&key)
            && entry.input.as_ptr() == std::sync::Arc::as_ptr(input)
            && entry.input.strong_count() > 0
            && entry.fragment_count == params.fragments.len()
        {
            entry.last_used_frame = self.frame_epoch;
            return entry.glyph_hash;
        }
        let glyph_hash =
            prepared_text_raster_sources_are_valid(params).then(|| text_glyph_hash(input));
        if self.input_cache.len() < MAX_TEXT_INPUT_CACHE_ENTRIES {
            self.input_cache.insert(
                key,
                CachedTextInput {
                    input: std::sync::Arc::downgrade(input),
                    fragment_count: params.fragments.len(),
                    glyph_hash,
                    last_used_frame: self.frame_epoch,
                },
            );
        }
        glyph_hash
    }

    fn begin_frame(&mut self) {
        self.frame_epoch = self.frame_epoch.wrapping_add(1);
        self.input_cache.retain(|_, entry| {
            entry.input.strong_count() > 0
                && self.frame_epoch.wrapping_sub(entry.last_used_frame)
                    <= MAX_TEXT_INPUT_UNUSED_FRAMES
        });
        self.evict_raster_cache();
        let mut atlas_reset = false;
        for atlas in self.persistent_atlases.values_mut() {
            if atlas.overflowed {
                atlas.reset();
                atlas_reset = true;
            }
        }
        if atlas_reset {
            // Cached instances bake atlas UVs; a reset invalidates
            // every slot.
            self.glyph_cache.clear();
        }
        self.evict_glyph_cache();
    }

    fn evict_glyph_cache(&mut self) {
        const MAX_GLYPH_CACHE_ENTRIES: usize = 4096;
        const MAX_GLYPH_CACHE_BYTES: usize = 64 * 1024 * 1024;
        const MAX_UNUSED_FRAMES: u64 = 120;
        let frame_epoch = self.frame_epoch;
        self.glyph_cache.retain(|_, entry| {
            frame_epoch.saturating_sub(entry.last_used_frame) <= MAX_UNUSED_FRAMES
        });
        let mut cached_bytes = self
            .glyph_cache
            .values()
            .map(CachedTextGlyphs::estimated_bytes)
            .sum::<usize>();
        if self.glyph_cache.len() <= MAX_GLYPH_CACHE_ENTRIES
            && cached_bytes <= MAX_GLYPH_CACHE_BYTES
        {
            return;
        }
        let mut entries = self
            .glyph_cache
            .iter()
            .map(|(key, entry)| (*key, entry.last_used_frame))
            .collect::<Vec<_>>();
        entries.sort_by_key(|(_, last_used)| *last_used);
        for (key, _) in entries {
            if self.glyph_cache.len() <= MAX_GLYPH_CACHE_ENTRIES
                && cached_bytes <= MAX_GLYPH_CACHE_BYTES
            {
                break;
            }
            if let Some(entry) = self.glyph_cache.remove(&key) {
                cached_bytes = cached_bytes.saturating_sub(entry.estimated_bytes());
            }
        }
    }

    fn evict_raster_cache(&mut self) {
        const MAX_RASTER_CACHE_ENTRIES: usize = 4096;
        const MAX_RASTER_CACHE_BYTES: usize = 64 * 1024 * 1024;
        const MAX_UNUSED_FRAMES: u64 = 180;
        let frame_epoch = self.frame_epoch;
        self.raster_cache.retain(|_, entry| {
            frame_epoch.saturating_sub(entry.last_used_frame) <= MAX_UNUSED_FRAMES
        });
        let mut cached_bytes = self
            .raster_cache
            .values()
            .map(|entry| entry.image.data.len())
            .sum::<usize>();
        if self.raster_cache.len() <= MAX_RASTER_CACHE_ENTRIES
            && cached_bytes <= MAX_RASTER_CACHE_BYTES
        {
            return;
        }
        let mut entries = self
            .raster_cache
            .iter()
            .map(|(key, entry)| (*key, entry.last_used_frame))
            .collect::<Vec<_>>();
        entries.sort_by_key(|(_, last_used)| *last_used);
        for (key, _) in entries {
            if self.raster_cache.len() <= MAX_RASTER_CACHE_ENTRIES
                && cached_bytes <= MAX_RASTER_CACHE_BYTES
            {
                break;
            }
            if let Some(entry) = self.raster_cache.remove(&key) {
                cached_bytes = cached_bytes.saturating_sub(entry.image.data.len());
            }
        }
    }

    fn destroy(&mut self) {
        self.pipelines = TextPipelines::default();
        self.raster_cache.clear();
        self.glyph_cache.clear();
        self.input_cache.clear();
        for (_, atlas) in self.persistent_atlases.drain() {
            atlas.texture.destroy();
        }
        self.scale_context = SwashScaleContext::new();
    }
}

impl TextGlyphs {
    fn iter(&self) -> impl Iterator<Item = &PreparedGlyphs> {
        self.mask.iter().chain(&self.color)
    }
}

impl PreparedGlyphs {
    fn has_own_atlas(&self) -> bool {
        matches!(self, Self::Own(glyphs) if glyphs.atlas.is_some())
    }

    fn len(&self) -> usize {
        match self {
            Self::Short(glyphs) => glyphs.len(),
            Self::Own(glyphs) => glyphs.instance_count as usize,
        }
    }
}

impl CachedTextGlyphs {
    fn estimated_bytes(&self) -> usize {
        self.glyphs.iter().map(PreparedGlyphs::len).sum::<usize>()
            * std::mem::size_of::<TextGlyphInstance>()
    }
}

fn text_glyph_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32x2,
        2 => Float32x2,
        3 => Float32x2,
        4 => Float32x4,
        5 => Float32,
        6 => Uint32
    ];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<TextGlyphInstance>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &ATTRS,
    }
}

fn text_depth_stencil_state() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Depth24PlusStencil8,
        depth_write_enabled: Some(false),
        depth_compare: Some(wgpu::CompareFunction::Always),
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
            read_mask: 0xff,
            write_mask: 0x00,
        },
        bias: Default::default(),
    }
}

fn create_text_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    key: TextRendererKey,
    kind: AtlasKind,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Text Shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../../shader/text.wgsl").into()),
    });
    let fragment_entry = match kind {
        AtlasKind::Mask => "fs_mask",
        AtlasKind::Color => "fs_color",
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Text Pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(text_glyph_vertex_layout())],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(fragment_entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: key.format,
                blend: Some(wgpu::BlendState {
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
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: key.stencil_enabled.then_some(text_depth_stencil_state()),
        multisample: wgpu::MultisampleState {
            count: key.sample_count,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview_mask: None,
        cache: None,
    })
}

impl TextPipelines {
    fn ensure_common(&mut self, device: &wgpu::Device) {
        if self.globals_layout.is_none() {
            self.globals_layout = Some(device.create_bind_group_layout(
                &wgpu::BindGroupLayoutDescriptor {
                    label: Some("Text Globals Bind Group Layout"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::VERTEX,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: true,
                                min_binding_size: wgpu::BufferSize::new(
                                    TEXT_DRAW_UNIFORM_BINDING_SIZE,
                                ),
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::VERTEX,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Storage { read_only: true },
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                    ],
                },
            ));
        }
        if self.atlas_layout.is_none() {
            self.atlas_layout = Some(device.create_bind_group_layout(
                &wgpu::BindGroupLayoutDescriptor {
                    label: Some("Text Atlas Bind Group Layout"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                    ],
                },
            ));
        }
        if self.sampler.is_none() {
            self.sampler = Some(device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Text Atlas Sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Nearest,
                min_filter: wgpu::FilterMode::Nearest,
                mipmap_filter: wgpu::MipmapFilterMode::Nearest,
                ..Default::default()
            }));
        }
    }

    fn ensure_pipeline(&mut self, device: &wgpu::Device, key: TextRendererKey, kind: AtlasKind) {
        self.ensure_common(device);
        if self.built.contains_key(&(key, kind)) {
            return;
        }
        let globals_layout = self.globals_layout.as_ref().expect("globals layout");
        let atlas_layout = self.atlas_layout.as_ref().expect("atlas layout");
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Text Pipeline Layout"),
            bind_group_layouts: &[Some(globals_layout), Some(atlas_layout)],
            immediate_size: 0,
        });
        let pipeline = BackgroundPipeline::request(device, move |device| {
            create_text_pipeline(device, &layout, key, kind)
        });
        self.built.insert((key, kind), pipeline);
    }

    /// Requests those that draw to `format`, unless they are there.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn prewarm(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sample_count: u32,
    ) {
        for stencil_enabled in [false, true] {
            let key = TextRendererKey {
                format,
                sample_count: sample_count.max(1),
                stencil_enabled,
            };
            self.ensure_pipeline(device, key, AtlasKind::Mask);
            self.ensure_pipeline(device, key, AtlasKind::Color);
        }
    }
}

/// `pipelines` are those requested on `device` before.
pub(crate) fn prewarm_text_pipeline_for_scope(
    scope: u64,
    device: &wgpu::Device,
    pipelines: TextPipelines,
    format: wgpu::TextureFormat,
    sample_count: u32,
) {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (scope, device, pipelines, format, sample_count);
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    with_text_resources(scope, |resources| {
        resources.pipelines = pipelines;
        // Those for another format were a wrong guess.
        let built = &mut resources.pipelines.built;
        built.retain(|(key, _), _| key.format == format);
        resources.pipelines.prewarm(device, format, sample_count);
    });
}

/// Requests the pipelines that draw to `format`, and adds them to `requested`.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn prepare_format(
    scope: u64,
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    requested: &mut Vec<BackgroundPipeline>,
) {
    with_text_resources(scope, |resources| {
        let pipelines = &mut resources.pipelines;
        pipelines.prewarm(device, format, 1);
        let built = pipelines.built.iter();
        let built = built.filter(|((key, _), _)| key.format == format);
        requested.extend(built.map(|(_, pipeline)| pipeline.clone()));
    });
}

#[cfg(any(test, feature = "renderer-test-support"))]
pub fn clear_text_resources_cache() {
    TEXT_RESOURCES.with(|slot| {
        for (_, mut resources) in slot.borrow_mut().drain() {
            resources.destroy();
        }
    });
}

pub(crate) fn begin_text_resources_frame_for_scope(scope: u64) {
    with_text_resources(scope, |resources| resources.begin_frame());
}

pub(super) fn release_scope(scope: u64) {
    let _ = TEXT_RESOURCES.try_with(|slot| {
        if let Some(mut resources) = slot.borrow_mut().remove(&scope) {
            resources.destroy();
        }
    });
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod shader_validation_tests;

#[cfg(test)]
mod pipeline_tests;
