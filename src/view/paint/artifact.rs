use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use rustc_hash::FxHashMap;

use crate::style::GradientRepeat;
use crate::view::base_component::Rect;
use crate::view::compositor::property_tree::PropertyTreeState;
use crate::view::compositor::property_tree::{
    ClipBehavior, ClipNodeId, ClipNodeRole, ClipNodeSnapshot, SnapNodeId,
};
use crate::view::frame_graph::scene::child_clips::ChildClip;
use crate::view::frame_graph::scene::groups::{GroupRefs, SegmentFrame};
use crate::view::node_arena::NodeKey;
use crate::view::render_pass::draw_rect_pass::{
    GradientKindGpu, GradientPaint, RectPassParams, RectRenderMode,
};
use crate::view::render_pass::shadow_module::{ShadowParams, ShadowShape};
use crate::view::render_pass::text_pass::{
    TextPassGlyphPaintInput, TextPassPreparedFragment, TextPassPreparedParams,
    TextPassPreparedStagingGlyphInput, TextPassPreparedStagingInput, TextPassRuleInput,
};
use crate::view::render_pass::texture_composite_pass::TextureCompositeParams;
use crate::view::sampled_texture::{
    SampledTextureAlphaMode, SampledTextureId, SampledTextureUpload, SvgRasterAssetId,
};
use crate::view::{ImageColors, ImageSampling, PixelFormat};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaintDeferredViewportSelfClipWitness {
    target_owner: NodeKey,
    stable_id: u64,
    clip: ClipNodeSnapshot,
}

impl PaintDeferredViewportSelfClipWitness {
    pub(crate) fn new(
        target_owner: NodeKey,
        stable_id: u64,
        clip: ClipNodeSnapshot,
        geometry: crate::view::compositor::property_tree::ClipGeometry,
    ) -> Option<Self> {
        (stable_id != 0
            && clip.id.owner == target_owner
            && clip.id.role == ClipNodeRole::SelfClip
            && clip.owner == target_owner
            && clip.parent.is_none()
            && clip.geometry == geometry
            && clip.behavior == ClipBehavior::Replace
            && clip.generation != 0)
            .then_some(Self {
                target_owner,
                stable_id,
                clip,
            })
    }

    pub(super) fn is_canonical_for(
        self,
        owner: NodeKey,
        stable_id: u64,
        authoritative_self_clip: Option<ClipNodeId>,
    ) -> bool {
        self.target_owner == owner
            && self.stable_id == stable_id
            && authoritative_self_clip == Some(self.clip.id)
            && self.clip.id.owner == owner
            && self.clip.owner == owner
            && self.clip.id.role == ClipNodeRole::SelfClip
            && self.clip.parent.is_none()
            && self.clip.behavior == ClipBehavior::Replace
            && self.clip.generation != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaintTextPreeditWitness {
    pub(crate) projection_owner: NodeKey,
    pub(crate) target_owner: NodeKey,
    pub(crate) target_stable_id: u64,
    pub(crate) local_start_char: usize,
    pub(crate) local_end_char: usize,
    pub(crate) target_start_byte: usize,
    pub(crate) target_end_byte: usize,
    pub(crate) target_caret_byte: usize,
    pub(crate) target_caret_char: usize,
}

impl PaintTextPreeditWitness {}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PaintTextSelectionWitness {
    pub(crate) target_owner: NodeKey,
    pub(crate) target_stable_id: u64,
    pub(crate) local_start: usize,
    pub(crate) local_end: usize,
    pub(crate) fill: [f32; 4],
}

/// One chunk and the commands it draws.
#[derive(Clone, Debug)]
pub(crate) struct RecordedChunk {
    pub(crate) metadata: PaintChunkMetadata,
    pub(crate) ops: Vec<PaintOp>,
}

/// The frame a chunk's geometry — bounds, payload identity and commands — is
/// expressed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaintChunkFrame {
    /// Relative to the origin of the layout frame named by the chunk's
    /// `properties.layout_position`: the owner's own frame, or the nearest
    /// ancestor's for a host without one. Translating that frame leaves the
    /// chunk unchanged; drawing places it at the frame's origin.
    Layout,
    /// Viewport space: hosts without a layout frame, and every chunk that
    /// has been placed.
    Viewport,
}

#[derive(Clone, Debug)]
pub(crate) struct PaintChunkMetadata {
    pub(crate) id: PaintChunkId,
    pub(crate) owner: NodeKey,
    pub(crate) frame: PaintChunkFrame,
    pub(crate) bounds: Rect,
    pub(crate) properties: PropertyTreeState,
    pub(crate) content_revision: PaintContentRevision,
    pub(crate) payload_identity: PaintPayloadIdentity,
}

impl PaintChunkMetadata {
    /// Bit for bit, so that both have the same commands.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        let bounds = |chunk: &Self| {
            let bounds = chunk.bounds;
            [bounds.x, bounds.y, bounds.width, bounds.height].map(f32::to_bits)
        };
        self.id == other.id
            && self.owner == other.owner
            && self.frame == other.frame
            && self.properties == other.properties
            && self.content_revision == other.content_revision
            && bounds(self) == bounds(other)
            && self.payload_identity == other.payload_identity
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PaintContentRevision {
    pub(crate) self_paint_revision: u64,
    pub(crate) topology_revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PaintChunkId {
    pub(crate) owner: NodeKey,
    pub(crate) scope: PaintPropertyScope,
    pub(crate) phase: PaintNodePhase,
    pub(crate) slot: u16,
    pub(crate) role: PaintChunkRole,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum PaintPropertyScope {
    #[default]
    SelfPaint,
    Contents,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum PaintNodePhase {
    #[default]
    BeforeChildren,
    AfterChildren,
}

/// What a host clips its children to, and which of them it does.
#[derive(Clone, Debug)]
pub(crate) struct RetainedChildMaskPlan {
    bounds: Rect,
    /// Top left, top right, bottom right, bottom left.
    radii: [f32; 4],
    in_scope_children: Arc<[NodeKey]>,
    overflow_children: Arc<[NodeKey]>,
}

impl RetainedChildMaskPlan {
    /// `are_outside` says of each child whether it is outside. What
    /// `previous` lists is shared when it is the same. `None` when the bounds
    /// are not those of a rectangle.
    pub(crate) fn new(
        bounds: Rect,
        radii: [f32; 4],
        children: &[NodeKey],
        are_outside: &[bool],
        previous: Option<&Self>,
    ) -> Option<Self> {
        let Rect {
            x,
            y,
            width,
            height,
        } = bounds;
        let is_finite = [x, y, x + width, y + height]
            .iter()
            .all(|at| at.is_finite());
        if !is_finite || width <= 0.0 || height <= 0.0 {
            return None;
        }
        // Every one of them is looked at, which takes less time than to stop
        // at the first.
        let is_any_outside = are_outside.iter().fold(false, |any, outside| any | outside);
        let part = |outside: bool, previous: Option<&Arc<[NodeKey]>>| {
            let part: Cow<'_, [NodeKey]> = match (is_any_outside, outside) {
                (true, _) => {
                    let part = children.iter().zip(are_outside);
                    let part = part.filter(|(_, is_outside)| **is_outside == outside);
                    part.map(|(child, _)| *child).collect()
                }
                (false, true) => Cow::default(),
                (false, false) => children.into(),
            };
            match previous {
                Some(previous) if **previous == *part => previous.clone(),
                _ => part.as_ref().into(),
            }
        };
        Some(Self {
            bounds,
            radii,
            in_scope_children: part(false, previous.map(|it| &it.in_scope_children)),
            overflow_children: part(true, previous.map(|it| &it.overflow_children)),
        })
    }

    pub(crate) fn in_scope_children(&self) -> &[NodeKey] {
        &self.in_scope_children
    }

    pub(crate) fn overflow_children(&self) -> &[NodeKey] {
        &self.overflow_children
    }

    /// What `owner`, which paints under `properties`, clips its contents to:
    /// relative to the frame it paints in if that is exact, or else to the
    /// viewport with everything scrolled to zero.
    pub(crate) fn child_clip(
        &self,
        owner: NodeKey,
        properties: PropertyTreeState,
        arena: &crate::view::node_arena::NodeArena,
    ) -> ChildClip {
        let local = self.rect_in_layout_frame(arena, &properties);
        let rect = local.unwrap_or(self.bounds);
        ChildClip {
            groups: GroupRefs {
                scroll: properties.scroll,
                layout_position: properties.layout_position.filter(|_| local.is_some()),
                frame: match local {
                    Some(_) => SegmentFrame::Layout,
                    None => SegmentFrame::Viewport,
                },
                snap: Some(SnapNodeId(owner)),
                ..GroupRefs::default()
            },
            rect: crate::ui::Rect::new(rect.x, rect.y, rect.width, rect.height),
            radii: self.radii,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PaintNodePlan<T> {
    pub(crate) before_children: Vec<T>,
    pub(crate) after_children: Vec<T>,
}

impl<T> Default for PaintNodePlan<T> {
    fn default() -> Self {
        Self {
            before_children: Vec::new(),
            after_children: Vec::new(),
        }
    }
}

impl<T> PaintNodePlan<T> {
    pub(crate) fn single_before(item: T) -> Self {
        Self {
            before_children: vec![item],
            after_children: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PaintChunkRole {
    SelfDecoration,
    TextGlyphs,
    ImageContent,
    SvgContent,
    GpuContent,
    SelectionUnderlay,
    TextDecoration,
    Caret,
    ScrollbarOverlay,
    FocusRing,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PaintOp {
    DrawRect(DrawRectOp),
    PreparedInlineIfcDecoration(Arc<PreparedInlineIfcDecorationOp>),
    PreparedShadow(PreparedShadowOp),
    PreparedText(PreparedTextOp),
    PreparedImage(PreparedImageOp),
    PreparedSvg(PreparedSvgOp),
    PreparedGpu(PreparedGpuOp),
}

impl PaintOp {
    pub(crate) fn inline_decoration(op: PreparedInlineIfcDecorationOp) -> Self {
        Self::PreparedInlineIfcDecoration(Arc::new(op))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DrawRectOp {
    pub(crate) params: RectPassParams,
    pub(crate) mode: RectRenderMode,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreparedInlineIfcDecorationOp {
    pub(crate) descriptor: PreparedInlineIfcDecorationDescriptor,
    pub(crate) fill: RectPassParams,
    pub(crate) border: Option<RectPassParams>,
    identity: PreparedInlineIfcDecorationIdentity,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreparedInlineIfcDecorationDescriptor {
    pub(crate) source: u64,
    pub(crate) line_index: usize,
    pub(crate) range: Range<usize>,
    pub(crate) style_key: [u8; 4],
    pub(crate) slice_insets: [f32; 4],
    pub(crate) is_first_for_source: bool,
    pub(crate) is_last_for_source: bool,
}

impl PreparedInlineIfcDecorationOp {
    pub(crate) fn new(
        descriptor: PreparedInlineIfcDecorationDescriptor,
        fill: RectPassParams,
        border: Option<RectPassParams>,
    ) -> Option<Self> {
        let identity =
            PreparedInlineIfcDecorationIdentity::from_parts(&descriptor, &fill, border.as_ref())?;
        Some(Self {
            descriptor,
            fill,
            border,
            identity,
        })
    }

    pub(crate) fn frozen_identity(&self) -> PreparedInlineIfcDecorationIdentity {
        self.identity.clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreparedInlineIfcDecorationIdentity {
    source: u64,
    line_index: usize,
    range: Range<usize>,
    style_key: [u8; 4],
    slice_insets_bits: [u32; 4],
    is_first_for_source: bool,
    is_last_for_source: bool,
    fill: PreparedInlineIfcRectIdentity,
    border: Option<PreparedInlineIfcRectIdentity>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PreparedInlineIfcRectIdentity {
    position_bits: [u32; 2],
    size_bits: [u32; 2],
    fill_color_bits: [u32; 4],
    opacity_bits: u32,
    border_width_bits: [u32; 4],
    border_radius_bits: [[u32; 2]; 4],
    border_color_bits: [u32; 4],
    border_side_color_bits: [[u32; 4]; 4],
    use_border_side_colors: bool,
    depth_bits: u32,
}

impl PreparedInlineIfcDecorationIdentity {
    fn from_parts(
        descriptor: &PreparedInlineIfcDecorationDescriptor,
        fill: &RectPassParams,
        border: Option<&RectPassParams>,
    ) -> Option<Self> {
        if descriptor.range.start > descriptor.range.end
            || descriptor
                .slice_insets
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0)
        {
            return None;
        }
        let fill_identity = PreparedInlineIfcRectIdentity::from_params(fill)?;
        let border_identity = match border {
            Some(border) => Some(PreparedInlineIfcRectIdentity::from_params(border)?),
            None => None,
        };
        let has_border = fill.border_widths.iter().any(|width| *width > 0.0);
        if has_border != border.is_some() {
            return None;
        }
        if let Some(border) = border {
            if fill.position.map(f32::to_bits) != border.position.map(f32::to_bits)
                || fill.size.map(f32::to_bits) != border.size.map(f32::to_bits)
                || fill.opacity.to_bits() != border.opacity.to_bits()
                || fill.border_widths.map(f32::to_bits) != border.border_widths.map(f32::to_bits)
                || fill.border_radii.map(|radius| radius.map(f32::to_bits))
                    != border.border_radii.map(|radius| radius.map(f32::to_bits))
                || fill.border_color.map(f32::to_bits) != border.border_color.map(f32::to_bits)
                || fill.border_side_colors.map(|color| color.map(f32::to_bits))
                    != border
                        .border_side_colors
                        .map(|color| color.map(f32::to_bits))
                || fill.use_border_side_colors != border.use_border_side_colors
                || fill.depth.to_bits() != border.depth.to_bits()
                || border.fill_color.map(f32::to_bits) != [0.0_f32.to_bits(); 4]
                || !border.use_border_side_colors
            {
                return None;
            }
        }
        Some(Self {
            source: descriptor.source,
            line_index: descriptor.line_index,
            range: descriptor.range.clone(),
            style_key: descriptor.style_key,
            slice_insets_bits: descriptor.slice_insets.map(f32::to_bits),
            is_first_for_source: descriptor.is_first_for_source,
            is_last_for_source: descriptor.is_last_for_source,
            fill: fill_identity,
            border: border_identity,
        })
    }
}

impl PreparedInlineIfcRectIdentity {
    fn from_params(params: &RectPassParams) -> Option<Self> {
        if params.position.iter().any(|value| !value.is_finite())
            || params
                .size
                .iter()
                .any(|value| !value.is_finite() || *value <= 0.0)
            || !((params.position[0] + params.size[0]).is_finite()
                && (params.position[1] + params.size[1]).is_finite())
            || !has_valid_colors(params)
            || !params.opacity.is_finite()
            || !(0.0..=1.0).contains(&params.opacity)
            || params
                .border_widths
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0)
            || params
                .border_radii
                .iter()
                .flatten()
                .any(|value| !value.is_finite() || *value < 0.0)
            || !params.depth.is_finite()
            || params.gradient.is_some()
            || params.border_gradient.is_some()
        {
            return None;
        }
        Some(Self {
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
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreparedShadowOp {
    pub(crate) shape: ShadowShape,
    pub(crate) params: ShadowParams,
    pub(crate) identity: PreparedShadowIdentity,
}

impl PreparedShadowOp {
    pub(crate) fn new(shape: ShadowShape, params: ShadowParams) -> Option<Self> {
        let identity = PreparedShadowIdentity::from_parts(&shape, params)?;
        Some(Self {
            shape,
            params,
            identity,
        })
    }

    pub(crate) fn is_inset(&self) -> bool {
        self.params.inset.is_some()
    }

    pub(crate) fn frozen_identity(&self) -> PreparedShadowIdentity {
        self.identity.clone()
    }

    /// Where this shadow can paint. An inset shadow stays inside its shape;
    /// an outer one moves by its offset and its blur reaches 1.5 blur radii
    /// past the shape, as the shadow module pads it, plus a pixel of rounding.
    pub(crate) fn ink_bounds(&self) -> Rect {
        let shape = self.shape;
        if self.is_inset() {
            return Rect {
                x: shape.x,
                y: shape.y,
                width: shape.width,
                height: shape.height,
            };
        }
        let reach = self.params.blur_radius.max(0.0) * 1.5 + 1.0;
        Rect {
            x: shape.x + self.params.offset_x - reach,
            y: shape.y + self.params.offset_y - reach,
            width: shape.width + reach * 2.0,
            height: shape.height + reach * 2.0,
        }
    }
}

/// A box's own ops in paint order: outer shadows go under its fill, inset ones
/// over the fill and under the border. The order of the shadows among
/// themselves stays, and outer ones already come first.
pub(crate) fn box_paint_ops(
    shadows: impl IntoIterator<Item = PreparedShadowOp>,
    fill: Option<DrawRectOp>,
    border: Option<DrawRectOp>,
) -> Vec<PaintOp> {
    let shadows = shadows.into_iter();
    let mut ops = Vec::with_capacity(shadows.size_hint().0 + 2);
    ops.extend(shadows.map(PaintOp::PreparedShadow));
    let first_inset = |op: &PaintOp| matches!(op, PaintOp::PreparedShadow(op) if op.is_inset());
    let inset = ops.iter().position(first_inset).unwrap_or(ops.len());
    if let Some(fill) = fill {
        ops.insert(inset, PaintOp::DrawRect(fill));
    }
    ops.extend(border.map(PaintOp::DrawRect));
    ops
}

/// The shadows and the rects among a box's own ops, each in paint order.
/// `None` when there is anything else.
fn split_box_paint_ops(ops: &[PaintOp]) -> Option<(Vec<&PreparedShadowOp>, Vec<&DrawRectOp>)> {
    let (mut shadows, mut rects) = (Vec::new(), Vec::new());
    for op in ops {
        match op {
            PaintOp::PreparedShadow(shadow) => shadows.push(shadow),
            PaintOp::DrawRect(rect) => rects.push(rect),
            _ => return None,
        }
    }
    Some((shadows, rects))
}

/// `bounds` grown to cover everything `shadows` paint. A chunk's bounds are
/// its ink: a surface rasters only the union of its chunks' bounds.
pub(crate) fn bounds_with_shadow_ink(bounds: Rect, shadows: &[PreparedShadowOp]) -> Rect {
    shadows.iter().fold(bounds, |bounds, shadow| {
        let ink = shadow.ink_bounds();
        let left = bounds.x.min(ink.x);
        let top = bounds.y.min(ink.y);
        let right = (bounds.x + bounds.width).max(ink.x + ink.width);
        let bottom = (bounds.y + bounds.height).max(ink.y + ink.height);
        Rect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreparedShadowIdentity {
    /// x, y, width, height, then the four corner radii.
    shape_bits: [u32; 8],
    offset_bits: [u32; 2],
    blur_radius_bits: u32,
    color_bits: [u32; 4],
    opacity_bits: u32,
    /// Spread, then the opening's four corner radii.
    inset_bits: Option<[u32; 5]>,
    /// Spread, then the caster's four corner radii.
    caster_bits: Option<[u32; 5]>,
}

impl PreparedShadowIdentity {
    pub(crate) fn is_inset(&self) -> bool {
        self.inset_bits.is_some()
    }

    fn from_parts(shape: &ShadowShape, params: ShadowParams) -> Option<Self> {
        let caster = params.caster.map(|caster| (caster.spread, caster.radii));
        let inset = params.inset.map(|inset| (inset.spread, inset.radii));
        let is_invalid = |edge: Option<(f32, [f32; 4])>| {
            edge.is_some_and(|(spread, radii)| {
                !spread.is_finite()
                    || radii
                        .iter()
                        .any(|radius| !radius.is_finite() || *radius < 0.0)
            })
        };
        let bits = |edge: Option<(f32, [f32; 4])>| {
            edge.map(|(spread, [tl, tr, br, bl])| [spread, tl, tr, br, bl].map(f32::to_bits))
        };
        if !shape.is_valid()
            || !params.offset_x.is_finite()
            || !params.offset_y.is_finite()
            || !params.blur_radius.is_finite()
            || params.blur_radius.to_bits() != params.blur_radius.max(0.0).to_bits()
            || params
                .color
                .iter()
                .any(|channel| !channel.is_finite() || !(0.0..=1.0).contains(channel))
            || !params.opacity.is_finite()
            || !(0.0..=1.0).contains(&params.opacity)
            || is_invalid(caster)
            || is_invalid(inset)
        {
            return None;
        }
        let [tl, tr, br, bl] = shape.radii;
        Some(Self {
            shape_bits: [shape.x, shape.y, shape.width, shape.height, tl, tr, br, bl]
                .map(f32::to_bits),
            offset_bits: [params.offset_x.to_bits(), params.offset_y.to_bits()],
            blur_radius_bits: params.blur_radius.to_bits(),
            color_bits: params.color.map(f32::to_bits),
            opacity_bits: params.opacity.to_bits(),
            inset_bits: bits(inset),
            caster_bits: bits(caster),
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PreparedTextOp {
    pub(crate) params: Arc<TextPassPreparedParams>,
    identity: PreparedTextIdentity,
}

impl PartialEq for PreparedTextOp {
    fn eq(&self, other: &Self) -> bool {
        // The identity is everything the parameters say.
        Arc::ptr_eq(&self.params, &other.params) || self.identity == other.identity
    }
}

impl PreparedTextOp {
    pub(crate) fn new(params: impl Into<Arc<TextPassPreparedParams>>) -> Option<Self> {
        let params = params.into();
        #[cfg(test)]
        prepared_text_identity_tests::note_construction();
        let identity = PreparedTextIdentity::from_params(&params)?;
        Some(Self { params, identity })
    }

    /// The same glyphs in `fragments`, which are where and in what color this
    /// draws them. `None` unless they are as many as before and hold them.
    pub(crate) fn with_fragments(&self, fragments: Vec<TextPassPreparedFragment>) -> Option<Self> {
        Some(Self {
            identity: self.identity.with_fragments(&fragments)?,
            params: Arc::new(TextPassPreparedParams {
                staging_input: self.params.staging_input.clone(),
                fragments,
                scissor_rect: self.params.scissor_rect,
                stencil_clip_id: self.params.stencil_clip_id,
            }),
        })
    }

    pub(crate) fn frozen_identity(&self) -> PreparedTextIdentity {
        self.identity.clone()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreparedImageOp {
    pub(crate) params: TextureCompositeParams,
    pub(crate) upload: SampledTextureUpload,
}

/// Arena- and registry-independent SVG raster payload frozen for one paint
/// artifact. SVG keeps a distinct op/identity from Image even though both
/// currently compile to `TextureCompositePass`; the typed boundary prevents
/// the two asset namespaces from becoming interchangeable by accident.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreparedSvgOp {
    pub(crate) params: TextureCompositeParams,
    pub(crate) upload: SampledTextureUpload,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreparedDrawRectIdentity {
    mode: RectRenderMode,
    params: PreparedDrawRectParamsIdentity,
}

/// Component-independent semantic and raster identity for a text selection
/// underlay.
///
/// The character range is intentionally duplicated beside the exact ordered
/// rectangle identities. The payload validates its own range, color, and draw
/// operations; no component-owned grammar is needed to make it canonical.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextSelectionPayloadIdentity {
    pub(crate) start_char: usize,
    pub(crate) end_char: usize,
    pub(crate) color_rgba_bits: [u32; 4],
    pub(crate) rects: Arc<[PreparedDrawRectIdentity]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaintArtifactContractViolation {
    SelectionRange,
    SelectionColor,
    SelectionRectIdentity,
}

/// Component-independent source facts for one text-selection underlay.
///
/// Geometry and prepared draw identities are deliberately absent here: the
/// recorder must obtain those from the emitted artifact and bind them through
/// [`TextSelectionPayloadIdentity`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaintTextSelectionSource {
    pub(crate) start_char: usize,
    pub(crate) end_char: usize,
    pub(crate) color_rgba_bits: [u32; 4],
}

impl PaintTextSelectionSource {
    pub(crate) fn is_canonical(self) -> bool {
        self.start_char < self.end_char
            && self
                .color_rgba_bits
                .map(f32::from_bits)
                .into_iter()
                .all(|channel| channel.is_finite() && (0.0..=1.0).contains(&channel))
    }
}

/// Generic semantic source for a resident text payload. These cases describe
/// emitted text primitives, not a component or surface grammar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaintTextContentSource {
    Glyphs,
    Selection(PaintTextSelectionSource),
    Preedit,
}

impl PaintTextContentSource {
    pub(crate) fn is_canonical(self) -> bool {
        match self {
            Self::Glyphs | Self::Preedit => true,
            Self::Selection(selection) => selection.is_canonical(),
        }
    }

    pub(crate) fn selection(self) -> Option<PaintTextSelectionSource> {
        match self {
            Self::Selection(selection) => Some(selection),
            Self::Glyphs | Self::Preedit => None,
        }
    }
}

/// Artifact-facing facts for one admitted atomic projection.
///
/// This intentionally contains neither the component's exact-shape grammar
/// nor layout/measure internals. The exact admission remains a transient
/// selector predicate; the recorder consumes only the owner topology
/// and projection geometry that the emitted artifact must reproduce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PaintAtomicProjectionArtifactSource {
    pub(crate) projection_text_owner: NodeKey,
    pub(crate) projection_text_bounds_bits: [u32; 4],
    /// `(owner, parent)` edges below the TextArea root.
    pub(crate) descendant_owner_topology: Arc<[(NodeKey, Option<NodeKey>)]>,
}

impl PaintAtomicProjectionArtifactSource {
    pub(crate) fn is_canonical_for(&self, text_area_root: NodeKey) -> bool {
        let [x, y, width, height] = self.projection_text_bounds_bits.map(f32::from_bits);
        if self.projection_text_owner == text_area_root
            || [x, y, width, height]
                .into_iter()
                .any(|value| !value.is_finite())
            || width <= 0.0
            || height <= 0.0
            || !(x + width).is_finite()
            || !(y + height).is_finite()
            || self.descendant_owner_topology.is_empty()
        {
            return false;
        }
        let mut parents = FxHashMap::default();
        if self
            .descendant_owner_topology
            .iter()
            .any(|&(owner, parent)| parents.insert(owner, parent).is_some())
        {
            return false;
        }
        let Some(Some(projection_root)) = parents.get(&self.projection_text_owner).copied() else {
            return false;
        };
        projection_root != text_area_root
            && parents.get(&projection_root) == Some(&Some(text_area_root))
            && self
                .descendant_owner_topology
                .iter()
                .all(|&(owner, parent)| {
                    owner != text_area_root
                        && parent.is_some_and(|parent| {
                            parent == text_area_root || parents.contains_key(&parent)
                        })
                })
    }
}

impl TextSelectionPayloadIdentity {
    fn validate_parts(&self) -> Result<(), PaintArtifactContractViolation> {
        if self.start_char >= self.end_char {
            return Err(PaintArtifactContractViolation::SelectionRange);
        }
        if self
            .color_rgba_bits
            .map(f32::from_bits)
            .into_iter()
            .any(|channel| !channel.is_finite() || !(0.0..=1.0).contains(&channel))
        {
            return Err(PaintArtifactContractViolation::SelectionColor);
        }
        if self.rects.is_empty()
            || self.rects.iter().any(|rect| {
                rect.mode != RectRenderMode::FillOnly
                    || rect.params.fill_color_bits != self.color_rgba_bits
                    || rect.params.opacity_bits != 1.0_f32.to_bits()
            })
        {
            return Err(PaintArtifactContractViolation::SelectionRectIdentity);
        }
        Ok(())
    }

    pub(crate) fn is_canonical(&self) -> bool {
        self.validate_parts().is_ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PreparedDrawRectParamsIdentity {
    position_bits: [u32; 2],
    size_bits: [u32; 2],
    fill_color_bits: [u32; 4],
    opacity_bits: u32,
    border_width_bits: [u32; 4],
    border_radius_bits: [[u32; 2]; 4],
    border_color_bits: [u32; 4],
    border_side_color_bits: [[u32; 4]; 4],
    use_border_side_colors: bool,
    depth_bits: u32,
    gradient: Option<PreparedGradientIdentity>,
    border_gradient: Option<PreparedGradientIdentity>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PreparedGradientIdentity {
    kind: GradientKindGpu,
    axis_bits: [u32; 4],
    repeat: GradientRepeat,
    stops: Arc<[PreparedGradientStopIdentity]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreparedGradientStopIdentity {
    color_bits: [u32; 4],
    position_bits: [u32; 4],
}

impl PreparedDrawRectIdentity {
    fn from_op(op: &DrawRectOp) -> Option<Self> {
        Some(Self {
            mode: op.mode,
            params: PreparedDrawRectParamsIdentity::from_params(&op.params)?,
        })
    }
}

/// Looks at every channel, which takes less than stopping at a bad one.
fn has_valid_colors(params: &RectPassParams) -> bool {
    let is_valid = |color: &[f32; 4]| {
        let are_valid = color.map(|channel| (channel >= 0.0) & (channel <= 1.0));
        are_valid == [true; 4]
    };
    is_valid(&params.fill_color)
        && is_valid(&params.border_color)
        && params.border_side_colors.iter().all(is_valid)
}

impl PreparedDrawRectParamsIdentity {
    fn from_params(params: &RectPassParams) -> Option<Self> {
        if params.position.iter().any(|value| !value.is_finite())
            || params
                .size
                .iter()
                .any(|value| !value.is_finite() || *value <= 0.0)
            || !((params.position[0] + params.size[0]).is_finite()
                && (params.position[1] + params.size[1]).is_finite())
            || !has_valid_colors(params)
            || !params.opacity.is_finite()
            || !(0.0..=1.0).contains(&params.opacity)
            || params
                .border_widths
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0)
            || params
                .border_radii
                .iter()
                .flatten()
                .any(|value| !value.is_finite() || *value < 0.0)
            || !params.depth.is_finite()
        {
            return None;
        }
        Some(Self {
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
            gradient: match params.gradient.as_ref() {
                Some(gradient) => Some(PreparedGradientIdentity::from_paint(gradient)?),
                None => None,
            },
            border_gradient: match params.border_gradient.as_ref() {
                Some(gradient) => Some(PreparedGradientIdentity::from_paint(gradient)?),
                None => None,
            },
        })
    }
}

impl PreparedGradientIdentity {
    fn from_paint(paint: &GradientPaint) -> Option<Self> {
        if paint.axis.iter().any(|value| !value.is_finite()) || paint.stops.is_empty() {
            return None;
        }
        let stops = paint
            .stops
            .iter()
            .map(|stop| {
                if stop
                    .color
                    .iter()
                    .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
                    || stop.pos.iter().any(|value| !value.is_finite())
                {
                    return None;
                }
                Some(PreparedGradientStopIdentity {
                    color_bits: stop.color.map(f32::to_bits),
                    position_bits: stop.pos.map(f32::to_bits),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            kind: paint.kind,
            axis_bits: paint.axis.map(f32::to_bits),
            repeat: paint.repeat,
            stops: stops.into(),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum PaintPayloadIdentity {
    #[default]
    None,
    Image(PreparedImageIdentity, Arc<[PreparedDrawRectIdentity]>),
    ImageWithShadows(
        PreparedImageIdentity,
        Arc<[PreparedShadowIdentity]>,
        Arc<[PreparedDrawRectIdentity]>,
    ),
    Gpu(PreparedGpuIdentity),
    Svg(PreparedSvgIdentity, Arc<[PreparedDrawRectIdentity]>),
    SvgWithShadows(
        PreparedSvgIdentity,
        Arc<[PreparedShadowIdentity]>,
        Arc<[PreparedDrawRectIdentity]>,
    ),
    PreparedShadows(
        Arc<[PreparedShadowIdentity]>,
        Arc<[PreparedDrawRectIdentity]>,
    ),
    PreparedTexts(Arc<[PreparedTextIdentity]>),
    PreparedRects(Arc<[PreparedDrawRectIdentity]>),
    TextSelection(TextSelectionPayloadIdentity),
    InlineIfcDecorations(
        Arc<[PreparedShadowIdentity]>,
        Arc<[PreparedInlineIfcDecorationIdentity]>,
    ),
}

/// Exact source record for a projection between two artifact coordinate spaces.
///
/// This is geometry/composite-side data. It validates how an already-recorded
/// host artifact projects into another artifact space, and must not be folded
/// into persistent texture keys or resident raster identity. Structural
/// equality includes the source origins and semantic revision; it is not a
/// derived spatial-transition comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaintArtifactSpaceTransition {
    from_origin_bits: [u32; 2],
    to_origin_bits: [u32; 2],
    semantic_revision: u64,
}

impl PaintArtifactSpaceTransition {
    pub(crate) fn from_bits(
        from_origin_bits: [u32; 2],
        to_origin_bits: [u32; 2],
        semantic_revision: u64,
    ) -> Option<Self> {
        let transition = Self {
            from_origin_bits,
            to_origin_bits,
            semantic_revision,
        };
        transition.is_canonical().then_some(transition)
    }

    pub(crate) fn is_canonical(self) -> bool {
        self.semantic_revision != 0
            && self
                .from_origin_bits
                .into_iter()
                .chain(self.to_origin_bits)
                .map(f32::from_bits)
                .all(f32::is_finite)
            && self.translation().is_some()
    }

    fn derived_translation(self) -> Option<[f32; 2]> {
        let from = self.from_origin_bits.map(f32::from_bits);
        let to = self.to_origin_bits.map(f32::from_bits);
        let translation = [to[0] - from[0], to[1] - from[1]];
        translation
            .into_iter()
            .all(f32::is_finite)
            .then_some(translation)
    }

    pub(crate) fn translation(self) -> Option<[f32; 2]> {
        self.derived_translation()
    }
}

pub(crate) fn preedit_glyph_identity_is_exact(
    identity: &PaintPayloadIdentity,
    bounds_bits: [u32; 4],
    foreground_color_bits: [u32; 4],
) -> bool {
    let PaintPayloadIdentity::PreparedTexts(texts) = identity else {
        return false;
    };
    let [text] = texts.as_ref() else {
        return false;
    };
    let glyphs = &text.glyphs.glyphs;
    if glyphs.is_empty()
        || text.fragments.is_empty()
        || glyphs.iter().any(|glyph| {
            glyph.paint.color.map(f32::to_bits) != foreground_color_bits
                || glyph.paint.opacity.to_bits() != 1.0_f32.to_bits()
        })
    {
        return false;
    }
    let mut left = f32::INFINITY;
    let mut top = f32::INFINITY;
    let mut right = f32::NEG_INFINITY;
    let mut bottom = f32::NEG_INFINITY;
    for fragment in text.fragments.iter() {
        let [x, y] = fragment.origin_bits.map(f32::from_bits);
        let [width, height] = fragment.size_bits.map(f32::from_bits);
        let [above, below, beside] = fragment.overhang_bits.map(f32::from_bits);
        left = left.min(x - beside);
        top = top.min(y - above);
        right = right.max(x + width + beside);
        bottom = bottom.max(y + height + below);
    }
    [left, top, right - left, bottom - top].map(f32::to_bits) == bounds_bits
}

pub(crate) fn preedit_underline_identity_is_exact(
    identity: &PaintPayloadIdentity,
    bounds_bits: [u32; 4],
    foreground_color_bits: [u32; 4],
) -> bool {
    let PaintPayloadIdentity::PreparedRects(rects) = identity else {
        return false;
    };
    if rects.is_empty() {
        return false;
    }
    let mut left = f32::INFINITY;
    let mut top = f32::INFINITY;
    let mut right = f32::NEG_INFINITY;
    let mut bottom = f32::NEG_INFINITY;
    for rect in rects.iter() {
        if rect.mode != RectRenderMode::FillOnly
            || rect.params.fill_color_bits != foreground_color_bits
            || rect.params.opacity_bits != 1.0_f32.to_bits()
            || rect.params.size_bits[1] != 1.0_f32.to_bits()
        {
            return false;
        }
        let [x, y] = rect.params.position_bits.map(f32::from_bits);
        let [width, height] = rect.params.size_bits.map(f32::from_bits);
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + width);
        bottom = bottom.max(y + height);
    }
    [left, top, right - left, bottom - top].map(f32::to_bits) == bounds_bits
}

/// Collects a fallible sequence into a shared slice, stopping at the first
/// `None`. One element, the usual count, goes straight into the shared
/// allocation instead of through a `Vec`.
fn collect_shared<T>(items: impl IntoIterator<Item = Option<T>>) -> Option<Arc<[T]>> {
    let mut items = items.into_iter();
    let Some(first) = items.next() else {
        return Some(Arc::from([]));
    };
    let first = first?;
    let Some(second) = items.next() else {
        return Some(Arc::from([first]));
    };
    let mut all = vec![first, second?];
    for item in items {
        all.push(item?);
    }
    Some(all.into())
}

impl PaintPayloadIdentity {
    /// Whether this is the identity of `ops`. The usual payloads are compared
    /// where they are, without building their identity.
    pub(crate) fn is_of(&self, ops: &[PaintOp]) -> bool {
        let are_rects = |rects: &[PreparedDrawRectIdentity], ops: &[PaintOp]| {
            let is_same = |(rect, op): (&PreparedDrawRectIdentity, &PaintOp)| match op {
                PaintOp::DrawRect(op) => {
                    PreparedDrawRectIdentity::from_op(op).is_some_and(|identity| identity == *rect)
                }
                _ => false,
            };
            rects.len() == ops.len() && rects.iter().zip(ops).all(is_same)
        };
        match self {
            Self::PreparedRects(rects) => are_rects(rects, ops),
            Self::PreparedShadows(shadows, rects) => {
                let (mut shadows, mut rects) = (shadows.iter(), rects.iter());
                let is_same = |op: &PaintOp| match op {
                    PaintOp::PreparedShadow(op) => shadows.next() == Some(&op.identity),
                    PaintOp::DrawRect(op) => {
                        let identity = PreparedDrawRectIdentity::from_op(op);
                        identity.is_some() && rects.next() == identity.as_ref()
                    }
                    _ => false,
                };
                ops.iter().all(is_same) && shadows.next().is_none() && rects.next().is_none()
            }
            Self::PreparedTexts(texts) => {
                let is_same = |(text, op): (&PreparedTextIdentity, &PaintOp)| match op {
                    PaintOp::PreparedText(op) => op.identity == *text,
                    _ => false,
                };
                texts.len() == ops.len() && texts.iter().zip(ops).all(is_same)
            }
            _ => self.rebuild_from_localized_ops(ops).as_ref() == Some(self),
        }
    }

    /// Rebuilds the same semantic payload variant from already-localized ops.
    /// Spatial bits may change; asset/source identity and typed payload shape
    /// must remain the variant and cardinality frozen by `self`.
    pub(crate) fn rebuild_from_localized_ops(&self, ops: &[PaintOp]) -> Option<Self> {
        match self {
            Self::Gpu(expected) => {
                let [PaintOp::PreparedGpu(op)] = ops else {
                    return None;
                };
                let identity = op.identity()?;
                (identity.source == expected.source).then_some(Self::Gpu(identity))
            }

            Self::None => ops.is_empty().then_some(Self::None),
            Self::PreparedRects(expected) => {
                if ops.len() != expected.len() {
                    return None;
                }
                Some(Self::PreparedRects(collect_shared(ops.iter().map(
                    |op| match op {
                        PaintOp::DrawRect(rect) => PreparedDrawRectIdentity::from_op(rect),
                        _ => None,
                    },
                ))?))
            }
            Self::TextSelection(selection) => {
                let rects = ops
                    .iter()
                    .map(|op| match op {
                        PaintOp::DrawRect(rect) => Some(rect),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()?;
                (rects.len() == selection.rects.len()).then(|| {
                    Self::prepared_text_selection(
                        selection.start_char,
                        selection.end_char,
                        selection.color_rgba_bits,
                        rects,
                    )
                })?
            }
            Self::PreparedShadows(expected_shadows, expected_rects) => {
                let (shadows, rects) = split_box_paint_ops(ops)?;
                if shadows.len() != expected_shadows.len() || rects.len() != expected_rects.len() {
                    return None;
                }
                Self::prepared_shadows_with_decoration(shadows, rects)
            }
            Self::PreparedTexts(expected) => {
                let texts = ops
                    .iter()
                    .map(|op| match op {
                        PaintOp::PreparedText(text) => Some(text),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()?;
                (texts.len() == expected.len()).then(|| Self::prepared_texts(texts))
            }
            Self::InlineIfcDecorations(expected_shadows, expected_decorations) => {
                let (mut shadows, mut decorations) = (Vec::new(), Vec::new());
                for op in ops {
                    match op {
                        PaintOp::PreparedShadow(shadow) => shadows.push(shadow),
                        PaintOp::PreparedInlineIfcDecoration(op) => decorations.push(op.as_ref()),
                        _ => return None,
                    }
                }
                (shadows.len() == expected_shadows.len()
                    && decorations.len() == expected_decorations.len())
                .then(|| Self::inline_ifc_decorations_with_shadows(shadows, decorations))
            }
            Self::Image(_, expected_rects) | Self::ImageWithShadows(_, _, expected_rects) => {
                let (PaintOp::PreparedImage(image), prefix) = ops.split_last()? else {
                    return None;
                };
                let shadow_count = match self {
                    Self::ImageWithShadows(_, shadows, _) => shadows.len(),
                    _ => 0,
                };
                let (shadows, rects) = split_box_paint_ops(prefix)?;
                (shadows.len() == shadow_count && rects.len() == expected_rects.len()).then(
                    || {
                        Self::image_with_shadows_and_decoration(
                            PreparedImageIdentity::from_op(image),
                            shadows,
                            rects,
                        )
                    },
                )?
            }
            Self::Svg(_, expected_rects) | Self::SvgWithShadows(_, _, expected_rects) => {
                let (PaintOp::PreparedSvg(svg), prefix) = ops.split_last()? else {
                    return None;
                };
                let shadow_count = match self {
                    Self::SvgWithShadows(_, shadows, _) => shadows.len(),
                    _ => 0,
                };
                let (shadows, rects) = split_box_paint_ops(prefix)?;
                (shadows.len() == shadow_count && rects.len() == expected_rects.len()).then(
                    || {
                        Self::svg_with_shadows_and_decoration(
                            PreparedSvgIdentity::from_op(svg)?,
                            shadows,
                            rects,
                        )
                    },
                )?
            }
        }
    }

    pub(crate) fn prepared_text_selection<'a>(
        start_char: usize,
        end_char: usize,
        color_rgba_bits: [u32; 4],
        rects: impl IntoIterator<Item = &'a DrawRectOp>,
    ) -> Option<Self> {
        let rects = Self::draw_rect_identities(rects)?;
        let selection = TextSelectionPayloadIdentity {
            start_char,
            end_char,
            color_rgba_bits,
            rects,
        };
        selection
            .is_canonical()
            .then_some(Self::TextSelection(selection))
    }

    /// Canonical ordered identity for generic rectangle-only paint phases.
    pub(crate) fn prepared_rects<'a>(
        rects: impl IntoIterator<Item = &'a DrawRectOp>,
    ) -> Option<Self> {
        Some(Self::PreparedRects(Self::draw_rect_identities(rects)?))
    }

    pub(crate) fn prepared_shadows_with_decoration<'a, 'b>(
        shadows: impl IntoIterator<Item = &'a PreparedShadowOp>,
        decoration: impl IntoIterator<Item = &'b DrawRectOp>,
    ) -> Option<Self> {
        Some(Self::PreparedShadows(
            collect_shared(
                shadows
                    .into_iter()
                    .map(|shadow| Some(shadow.frozen_identity())),
            )?,
            Self::draw_rect_identities(decoration)?,
        ))
    }

    pub(crate) fn image_with_shadows_and_decoration<'a, 'b>(
        image: PreparedImageIdentity,
        shadows: impl IntoIterator<Item = &'a PreparedShadowOp>,
        decoration: impl IntoIterator<Item = &'b DrawRectOp>,
    ) -> Option<Self> {
        let shadows = shadows
            .into_iter()
            .map(PreparedShadowOp::frozen_identity)
            .collect::<Vec<_>>();
        let decoration = Self::draw_rect_identities(decoration)?;
        if shadows.is_empty() {
            Some(Self::Image(image, decoration))
        } else {
            Some(Self::ImageWithShadows(image, shadows.into(), decoration))
        }
    }

    pub(crate) fn svg_with_shadows_and_decoration<'a, 'b>(
        svg: PreparedSvgIdentity,
        shadows: impl IntoIterator<Item = &'a PreparedShadowOp>,
        decoration: impl IntoIterator<Item = &'b DrawRectOp>,
    ) -> Option<Self> {
        let shadows = shadows
            .into_iter()
            .map(PreparedShadowOp::frozen_identity)
            .collect::<Vec<_>>();
        let decoration = Self::draw_rect_identities(decoration)?;
        if shadows.is_empty() {
            Some(Self::Svg(svg, decoration))
        } else {
            Some(Self::SvgWithShadows(svg, shadows.into(), decoration))
        }
    }

    fn draw_rect_identities<'a>(
        decoration: impl IntoIterator<Item = &'a DrawRectOp>,
    ) -> Option<Arc<[PreparedDrawRectIdentity]>> {
        collect_shared(
            decoration
                .into_iter()
                .map(PreparedDrawRectIdentity::from_op),
        )
    }

    pub(crate) fn prepared_texts<'a>(texts: impl IntoIterator<Item = &'a PreparedTextOp>) -> Self {
        Self::PreparedTexts(
            texts
                .into_iter()
                .map(PreparedTextOp::frozen_identity)
                .collect::<Vec<_>>()
                .into(),
        )
    }

    pub(crate) fn inline_ifc_decorations_with_shadows<'a, 'b>(
        shadows: impl IntoIterator<Item = &'a PreparedShadowOp>,
        decorations: impl IntoIterator<Item = &'b PreparedInlineIfcDecorationOp>,
    ) -> Self {
        Self::InlineIfcDecorations(
            shadows
                .into_iter()
                .map(PreparedShadowOp::frozen_identity)
                .collect::<Vec<_>>()
                .into(),
            decorations
                .into_iter()
                .map(PreparedInlineIfcDecorationOp::frozen_identity)
                .collect::<Vec<_>>()
                .into(),
        )
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PreparedTextIdentity {
    /// The glyphs of the op itself, valid when an identity holds them.
    glyphs: Arc<TextPassPreparedStagingInput>,
    fragments: Arc<[PreparedTextFragmentIdentity]>,
    scissor_rect: Option<[u32; 4]>,
    stencil_clip_id: Option<u8>,
}

impl PartialEq for PreparedTextIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.fragments == other.fragments
            && self.scissor_rect == other.scissor_rect
            && self.stencil_clip_id == other.stencil_clip_id
            && (Arc::ptr_eq(&self.glyphs, &other.glyphs) || self.glyphs.is_drawn_as(&other.glyphs))
    }
}

impl Eq for PreparedTextIdentity {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreparedTextFragmentIdentity {
    origin_bits: [u32; 2],
    size_bits: [u32; 2],
    overhang_bits: [u32; 3],
    color_bits: [u32; 4],
    /// The least and greatest local glyph position on each axis, or `None`
    /// when no glyph is in this fragment. Derived from the glyphs, so it adds
    /// nothing to equality; it lets a translation be checked per fragment.
    local_extent_bits: Option<[[u32; 2]; 2]>,
}

impl PreparedTextFragmentIdentity {
    /// Whether every glyph in it is somewhere finite.
    fn holds_its_glyphs(&self) -> bool {
        let [x, y] = self.origin_bits.map(f32::from_bits);
        self.local_extent_bits
            .iter()
            .flatten()
            .map(|local| local.map(f32::from_bits))
            .all(|[dx, dy]| (x + dx).is_finite() && (y + dy).is_finite())
    }

    fn from_fragment(fragment: &TextPassPreparedFragment) -> Option<Self> {
        if fragment.origin.iter().any(|value| !value.is_finite())
            || fragment
                .size
                .iter()
                .any(|value| !value.is_finite() || *value <= 0.0)
            || fragment
                .overhang
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0)
            || !fragment.color.iter().all(is_unit)
        {
            return None;
        }
        Some(PreparedTextFragmentIdentity {
            origin_bits: fragment.origin.map(f32::to_bits),
            size_bits: fragment.size.map(f32::to_bits),
            overhang_bits: fragment.overhang.map(f32::to_bits),
            color_bits: fragment.color.map(f32::to_bits),
            local_extent_bits: None,
        })
    }
}

fn is_unit(value: &f32) -> bool {
    (0.0..=1.0).contains(value)
}

/// Whether an identity may hold `glyph`, which is in one of `fragments`.
fn is_valid_text_glyph(
    glyph: &TextPassPreparedStagingGlyphInput,
    fragments: &[TextPassPreparedFragment],
) -> bool {
    let TextPassPreparedStagingGlyphInput { raster, paint } = glyph;
    raster.font_data.as_ref().is_some_and(|font_data| {
        font_data.data.id() == raster.font_data_id && font_data.index == raster.font_index
    }) && raster.glyph_id <= u16::MAX as u32
        && raster.font_size.is_finite()
        && raster.font_size > 0.0
        && is_valid_text_paint(paint, fragments)
}

fn is_valid_text_paint(
    paint: &TextPassGlyphPaintInput,
    fragments: &[TextPassPreparedFragment],
) -> bool {
    paint.local_pos.iter().all(|value| value.is_finite())
        && paint.color.iter().all(is_unit)
        && is_unit(&paint.opacity)
        && fragments
            .get(paint.fragment_index as usize)
            .is_some_and(|fragment| {
                let [x, y] = fragment.origin;
                (x + paint.local_pos[0]).is_finite() && (y + paint.local_pos[1]).is_finite()
            })
}

impl PreparedTextIdentity {
    fn with_fragments(&self, fragments: &[TextPassPreparedFragment]) -> Option<Self> {
        if fragments.len() != self.fragments.len() {
            return None;
        }
        let fragments = std::iter::zip(fragments, self.fragments.iter())
            .map(|(fragment, old)| {
                let fragment = PreparedTextFragmentIdentity {
                    local_extent_bits: old.local_extent_bits,
                    ..PreparedTextFragmentIdentity::from_fragment(fragment)?
                };
                fragment.holds_its_glyphs().then_some(fragment)
            })
            .collect::<Option<Arc<[_]>>>()?;
        Some(Self {
            fragments,
            ..self.clone()
        })
    }

    fn valid_header(
        scale_factor: f32,
        glyph_count: usize,
        fragments: &[TextPassPreparedFragment],
        scissor_rect: Option<[u32; 4]>,
    ) -> bool {
        scale_factor.is_finite()
            && scale_factor > 0.0
            && glyph_count != 0
            && !fragments.is_empty()
            && !scissor_rect.is_some_and(|[_, _, width, height]| width == 0 || height == 0)
    }

    fn from_params(params: &TextPassPreparedParams) -> Option<Self> {
        if !Self::valid_header(
            params.staging_input.scale_factor,
            params.staging_input.glyphs.len(),
            &params.fragments,
            params.scissor_rect,
        ) {
            return None;
        }
        let mut fragments = params
            .fragments
            .iter()
            .map(PreparedTextFragmentIdentity::from_fragment)
            .collect::<Option<Vec<_>>>()?;
        let is_valid_rule = |rule: &TextPassRuleInput| {
            rule.size
                .iter()
                .all(|side| side.is_finite() && *side >= 0.0)
                && is_valid_text_paint(&rule.paint, &params.fragments)
        };
        if !params.staging_input.rules.iter().all(is_valid_rule) {
            return None;
        }
        let mut extents = vec![None::<[[f32; 2]; 2]>; fragments.len()];
        for glyph in &params.staging_input.glyphs {
            if !is_valid_text_glyph(glyph, &params.fragments) {
                return None;
            }
            let local = glyph.paint.local_pos;
            let extent = &mut extents[glyph.paint.fragment_index as usize];
            *extent = Some(match *extent {
                None => [local, local],
                Some([min, max]) => [
                    [min[0].min(local[0]), min[1].min(local[1])],
                    [max[0].max(local[0]), max[1].max(local[1])],
                ],
            });
        }
        for (fragment, extent) in fragments.iter_mut().zip(extents) {
            fragment.local_extent_bits =
                extent.map(|extent| extent.map(|point| point.map(f32::to_bits)));
        }
        Some(Self {
            glyphs: params.staging_input.clone(),
            fragments: fragments.into(),
            scissor_rect: params.scissor_rect,
            stencil_clip_id: params.stencil_clip_id,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PreparedImageIdentity {
    pub(crate) sampled_texture_id: SampledTextureId,
    pub(crate) generation: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: PixelFormat,
    pub(crate) alpha_mode: SampledTextureAlphaMode,
    pub(crate) sampling: ImageSampling,
    pub(crate) colors: ImageColors,
    pub(crate) pixel_len: usize,
    /// Identity of the immutable, frame-frozen pixel allocation. Together
    /// with generation, dimensions, and length this detects upload Arc
    /// replacement between metadata and full recording.
    pub(crate) pixel_ptr: usize,
    pub(crate) bounds_bits: [u32; 4],
    pub(crate) uv_bounds_bits: Option<[u32; 4]>,
    pub(crate) opacity_bits: u32,
    pub(crate) source_is_premultiplied: bool,
}

impl PreparedImageIdentity {
    pub(crate) fn from_op(op: &PreparedImageOp) -> Self {
        Self {
            sampled_texture_id: op.upload.id,
            generation: op.upload.generation,
            width: op.upload.width,
            height: op.upload.height,
            format: op.upload.format,
            alpha_mode: op.upload.alpha_mode,
            sampling: op.upload.sampling,
            colors: op.upload.colors,
            pixel_len: op.upload.pixels.len(),
            pixel_ptr: op.upload.pixels.as_ptr() as usize,
            bounds_bits: op.params.bounds.map(f32::to_bits),
            uv_bounds_bits: op.params.uv_bounds.map(|bounds| bounds.map(f32::to_bits)),
            opacity_bits: op.params.opacity.to_bits(),
            source_is_premultiplied: op.params.source_is_premultiplied,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PreparedSvgIdentity {
    pub(crate) svg_raster_asset_id: SvgRasterAssetId,
    pub(crate) generation: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: PixelFormat,
    pub(crate) alpha_mode: SampledTextureAlphaMode,
    pub(crate) sampling: ImageSampling,
    pub(crate) pixel_len: usize,
    /// Identity of the immutable, frame-frozen raster allocation.
    pub(crate) pixel_ptr: usize,
    pub(crate) bounds_bits: [u32; 4],
    pub(crate) uv_bounds_bits: Option<[u32; 4]>,
    pub(crate) opacity_bits: u32,
    pub(crate) source_is_premultiplied: bool,
}

impl PreparedSvgIdentity {
    pub(crate) fn from_op(op: &PreparedSvgOp) -> Option<Self> {
        let SampledTextureId::SvgRaster(svg_raster_asset_id) = op.upload.id else {
            return None;
        };
        Some(Self {
            svg_raster_asset_id,
            generation: op.upload.generation,
            width: op.upload.width,
            height: op.upload.height,
            format: op.upload.format,
            alpha_mode: op.upload.alpha_mode,
            sampling: op.upload.sampling,
            pixel_len: op.upload.pixels.len(),
            pixel_ptr: op.upload.pixels.as_ptr() as usize,
            bounds_bits: op.params.bounds.map(f32::to_bits),
            uv_bounds_bits: op.params.uv_bounds.map(|bounds| bounds.map(f32::to_bits)),
            opacity_bits: op.params.opacity.to_bits(),
            source_is_premultiplied: op.params.source_is_premultiplied,
        })
    }
}

mod layout_frame;
pub(crate) use layout_frame::{artifact_plan_in_layout_frame, metadata_plan_in_layout_frame};

#[cfg(test)]
mod prepared_text_identity_tests;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreparedGpuOp {
    pub(crate) params: TextureCompositeParams,
    pub(crate) source: crate::view::gpu_paint::GpuPaintSource,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreparedGpuIdentity {
    source: crate::view::gpu_paint::GpuPaintSource,
    bounds: [u32; 4],
    opacity: u32,
}
impl PreparedGpuOp {
    pub(crate) fn identity(&self) -> Option<PreparedGpuIdentity> {
        let p = &self.params;
        (p.bounds.iter().all(|v| v.is_finite())
            && p.bounds[2] > 0.0
            && p.bounds[3] > 0.0
            && p.opacity.is_finite()
            && (0.0..=1.0).contains(&p.opacity)
            && p.source_is_premultiplied
            && !p.use_mask
            && p.quad_positions.is_none()
            && p.uv_bounds.is_none()
            && p.mask_uv_bounds.is_none()
            && p.scissor_rect.is_none())
        .then(|| PreparedGpuIdentity {
            source: self.source.clone(),
            bounds: p.bounds.map(f32::to_bits),
            opacity: p.opacity.to_bits(),
        })
    }
}
