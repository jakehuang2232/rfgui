use std::rc::Rc;
use std::sync::Arc;

use crate::rare::Rare;
use crate::style::{
    BackfaceVisibility, ColorLike, Cursor, FontSize, FontVariant, StoredColor, TextWrap,
    TransformKind, TransformStyle,
};
use crate::view::inline_formatting_context::{
    InlineFormattingContext, InlineIfcAlignment, InlineIfcSourceCarets, InlineIfcTextPassPaintInput,
};
use glam::{Mat4, Vec3, Vec4};
use std::hash::{Hash, Hasher};

use super::{BoxModelSnapshot, ElementTrait, Position, Size};
use crate::view::layout::LayoutState;

mod cache;
mod events;
mod hit_test;
mod layout;
mod measure;
mod paint_cache;
mod profile;
mod props;
mod render;
mod style;
mod transition;

#[cfg(test)]
mod tests;

use self::cache::TextLayoutCache;

/// Per-visual-line geometry installed by an inline IFC root that owns this
/// Text node's glyphs. `rect` is the full line box (layout bounds, caret
/// height); `text_rect` is the baseline-aligned glyph box (where text
/// paints, used for fragment-position and selection geometry).
/// Coordinates are absolute viewport space once installed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextIfcOwnedLine {
    pub(crate) rect: crate::ui::Rect,
    pub(crate) text_rect: crate::ui::Rect,
    pub(crate) char_range: std::ops::Range<usize>,
}

/// The caret stops of the lines an inline IFC root installed, one x per char
/// boundary of a line, computed when first asked for.
#[derive(Clone)]
pub(crate) struct TextIfcOwnedCarets {
    pub(crate) carets: Rc<InlineIfcSourceCarets>,
    /// Viewport x of the content they are relative to.
    pub(crate) origin_x: f32,
}

impl TextIfcOwnedCarets {
    fn on_line(&self, line: usize) -> impl DoubleEndedIterator<Item = f32> + ExactSizeIterator {
        let xs = self.carets.lines().get(line).map_or(&[][..], Vec::as_slice);
        xs.iter().map(|x| x + self.origin_x)
    }

    fn first(&self, line: usize) -> Option<f32> {
        self.on_line(line).next()
    }

    fn last(&self, line: usize) -> Option<f32> {
        self.on_line(line).next_back()
    }

    fn at(&self, line: usize, boundary: usize) -> Option<f32> {
        self.on_line(line).nth(boundary)
    }
}

struct TextInlineIfcOwnedState {
    lines: Arc<[TextIfcOwnedLine]>,
    carets: TextIfcOwnedCarets,
    paint_input: Arc<InlineIfcTextPassPaintInput>,
    /// Absolute glyph-derived bounds used only as the TextPass fragment.
    /// Hit testing and caret geometry continue to use `lines`.
    paint_bounds: crate::ui::Rect,
    /// The point it meets the pixel grid with, if that is not where the box
    /// around it does.
    snap_point: Option<[f32; 2]>,
    /// Where it is in the box around it, which its transform is measured from.
    spatial_placement: Option<super::SpatialPlacementSnapshot>,
}

/// What a Text draws with when neither its style nor an ancestor sets the
/// value.
pub(super) const DEFAULT_FONT_SIZE: f32 = 16.0;
pub(super) const DEFAULT_LINE_HEIGHT: f32 = 1.25;
pub(super) const DEFAULT_FONT_WEIGHT: u16 = 400;
pub(super) const DEFAULT_COLOR: crate::style::Color = crate::style::Color::rgb(0x11, 0x11, 0x11);

#[derive(Clone, Copy, Default)]
pub(super) struct TextExplicitProps(u16);

impl TextExplicitProps {
    pub(super) const FONT_FAMILY: u16 = 1 << 0;
    pub(super) const FONT_WEIGHT: u16 = 1 << 1;
    pub(super) const COLOR: u16 = 1 << 2;
    pub(super) const CURSOR: u16 = 1 << 3;
    pub(super) const TEXT_WRAP: u16 = 1 << 4;
    pub(super) const LINE_HEIGHT: u16 = 1 << 5;
    pub(super) const VERTICAL_ALIGN: u16 = 1 << 6;
    pub(super) const FONT_VARIANT: u16 = 1 << 7;

    pub(super) fn contains(self, flag: u16) -> bool {
        self.0 & flag != 0
    }

    pub(super) fn insert(&mut self, flag: u16) {
        self.0 |= flag;
    }
}

impl TextIfcOwnedLine {
    pub(crate) fn shifted(mut self, dx: f32, dy: f32) -> Self {
        self.rect.x += dx;
        self.rect.y += dy;
        self.text_rect.x += dx;
        self.text_rect.y += dy;
        self
    }
}

pub struct Text {
    pub(super) position: Position,
    pub(super) size: Size,
    pub(super) layout_override_width: Option<f32>,
    pub(super) layout_override_height: Option<f32>,
    /// The assigned size the last `place` used.
    pub(super) placed_override: [Option<f32>; 2],
    pub(super) content: String,
    /// Signature of `content`, refreshed with every write so paint
    /// observation hashes a word instead of the whole text.
    pub(super) content_hash: u64,
    pub(super) color: StoredColor,
    pub(super) font_families: Vec<String>,
    pub(super) font_size: f32,
    pub(super) line_height: f32,
    pub(super) font_weight: u16,
    pub(super) font_variant: FontVariant,
    pub(super) align: InlineIfcAlignment,
    pub(super) opacity: f32,
    opacity_is_animating: bool,
    transition: Rare<transition::TextTransition>,
    /// The animated color of an ancestor, drawn while it animates.
    pub(super) inherited_color_override: Option<crate::style::Color>,
    transform: Rare<TransformStyle>,
    pub(super) resolved_transform: Option<Box<Mat4>>,
    pub(super) backface_visibility: BackfaceVisibility,
    /// Hidden backface and the resolved transform shows the back.
    pub(super) backface_culled: bool,
    pub(super) ignore_pointer: bool,
    pub(super) auto_width: bool,
    pub(super) auto_height: bool,
    pub(super) text_wrap: TextWrap,
    pub(super) cursor: Cursor,
    /// Effective `vertical-align` for this Text node. Default
    /// `Baseline`; written by the style or the parent cascade.
    pub(super) vertical_align: crate::style::VerticalAlign,
    pub(super) layout_cache: TextLayoutCache,
    /// The width of the content without soft wraps, once measured.
    pub(super) natural_width: Option<f32>,
    /// Shaped context installed by the last measure; render and the
    /// hit-test/caret APIs consume this same context.
    pub(super) shaped_context: Option<Arc<InlineFormattingContext>>,
    inline_ifc_owned: Option<Box<TextInlineIfcOwnedState>>,
    paint_memo: std::cell::RefCell<Option<Box<paint_cache::TextPaintMemo>>>,
    pub(super) node_id: u64,
    pub(super) parent_id: Option<u64>,
    pub(super) dirty_flags: super::DirtyFlags,
    /// Whether the last `place` did anything.
    was_placed: bool,
    pub(super) last_layout_constraints: Option<crate::view::base_component::LayoutConstraints>,
    pub(super) last_layout_placement: Option<crate::view::base_component::LayoutPlacement>,
    pub(super) layout_state: LayoutState,
    // 軌 A #7: per-prop "set explicitly by the author?" flags. Flipped
    // to `true` by the public setters (cold convert and incremental
    // updates both go through setters, so the flags stay accurate).
    // `apply_inherited` (the cascade side of this pair) only writes
    // props whose flag is currently `false`, so explicit authorship
    // always wins over an ancestor's cascade.
    pub(super) explicit_props: TextExplicitProps,
    /// The font size that was set, whose unit may count from what it
    /// inherits. `font_size` has it in pixels.
    own_font_size: Option<FontSize>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextInlineIfcStyleMetadata {
    pub(crate) font_size: f32,
    pub(crate) line_height: f32,
    pub(crate) font_weight: u16,
    pub(crate) font_variant: FontVariant,
    pub(crate) font_families: Vec<String>,
    pub(crate) vertical_align: crate::style::VerticalAlign,
}

impl TextInlineIfcStyleMetadata {
    /// What a Text is shaped with, whatever its color: that is given to its
    /// glyphs where they are drawn.
    pub(crate) const BRUSH: crate::style::Color = crate::style::Color::rgb(255, 255, 255);
}

pub(crate) use self::profile::{
    TextMeasureProfile, reset_text_measure_profile, set_text_measure_profile_enabled,
    take_text_measure_profile,
};
impl Text {
    pub(crate) fn paint_signature_inputs_are_tracked(&self) -> bool {
        self.color.is_immutable()
    }
    pub fn from_content(content: impl Into<String>) -> Self {
        let mut text = Self::new(0.0, 0.0, 10_000.0, 10_000.0, content);
        text.set_auto_width(true);
        text.set_auto_height(true);
        text
    }

    pub fn from_content_with_id(id: u64, content: impl Into<String>) -> Self {
        let mut text = Self::new_with_id(id, 0.0, 0.0, 10_000.0, 10_000.0, content);
        text.set_auto_width(true);
        text.set_auto_height(true);
        text
    }

    pub fn new(x: f32, y: f32, width: f32, height: f32, content: impl Into<String>) -> Self {
        Self::new_with_id(0, x, y, width, height, content)
    }

    pub fn new_with_id(
        id: u64,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        content: impl Into<String>,
    ) -> Self {
        let content = content.into();
        Self {
            node_id: id,
            parent_id: None,
            position: Position { x, y },
            size: Size { width, height },
            layout_override_width: None,
            layout_override_height: None,
            placed_override: [None; 2],
            content_hash: content_signature(&content),
            content,
            color: StoredColor::Plain(DEFAULT_COLOR),
            font_families: Vec::new(),
            font_size: DEFAULT_FONT_SIZE,
            line_height: DEFAULT_LINE_HEIGHT,
            font_weight: DEFAULT_FONT_WEIGHT,
            font_variant: FontVariant::NORMAL,
            align: InlineIfcAlignment::Left,
            opacity: 1.0,
            opacity_is_animating: false,
            transition: Rare::default(),
            inherited_color_override: None,
            transform: Rare::default(),
            resolved_transform: None,
            backface_visibility: BackfaceVisibility::Visible,
            backface_culled: false,
            ignore_pointer: false,
            auto_width: false,
            auto_height: false,
            text_wrap: TextWrap::Wrap,
            cursor: Cursor::Default,
            vertical_align: crate::style::VerticalAlign::Baseline,
            layout_cache: TextLayoutCache::default(),
            natural_width: None,
            shaped_context: None,
            inline_ifc_owned: None,
            paint_memo: Default::default(),
            dirty_flags: super::DirtyFlags::ALL,
            was_placed: true,
            last_layout_constraints: None,
            last_layout_placement: None,
            layout_state: LayoutState::new(x, y, width, height),
            explicit_props: TextExplicitProps::default(),
            own_font_size: None,
        }
    }

    fn update_resolved_transform(&mut self) {
        self.resolved_transform = self.compute_transform_matrix().map(Box::new);
        let culled = self.backface_visibility == BackfaceVisibility::Hidden
            && self
                .resolved_transform
                .as_deref()
                .copied()
                .is_some_and(super::is_back_facing);
        if culled != self.backface_culled {
            self.backface_culled = culled;
            self.dirty_flags = self.dirty_flags.union(super::DirtyFlags::PAINT);
        }
    }

    /// The box around the text as its transform draws it, if it has one.
    pub(crate) fn transformed_bounds(&self) -> Option<super::Rect> {
        let position = self.layout_state.layout_position;
        let size = self.layout_state.layout_size;
        self.resolved_transform.as_deref().map(|&matrix| {
            super::element::transformed_bounds(
                matrix,
                super::Rect {
                    x: position.x,
                    y: position.y,
                    width: size.width,
                    height: size.height,
                },
            )
        })
    }

    /// Where the text draws the point `(x, y)` of its parent's children,
    /// before its transform; `None` if it draws nothing there.
    pub(crate) fn point_before_transform(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        self.resolved_transform
            .as_deref()
            .map_or(Some((x, y)), |&matrix| {
                super::element::point_before_transform(matrix, x, y)
            })
    }

    fn compute_local_transform_payload(&self) -> Option<(Mat4, Vec3)> {
        if self.transform.list.as_slice().is_empty() {
            return None;
        }
        let size = self.layout_state.layout_size;
        let origin = Vec3::new(
            self.transform
                .origin
                .x()
                .resolve_with_base(Some(size.width.max(0.0)), 0.0, 0.0)
                .unwrap_or(0.0),
            self.transform
                .origin
                .y()
                .resolve_with_base(Some(size.height.max(0.0)), 0.0, 0.0)
                .unwrap_or(0.0),
            self.transform.origin.z(),
        );
        let mut transform = Mat4::IDENTITY;
        for entry in self.transform.list.as_slice() {
            let next = match entry.kind() {
                TransformKind::Translate { x, y, z } => Mat4::from_translation(Vec3::new(
                    x.resolve_with_base(Some(size.width.max(0.0)), 0.0, 0.0)
                        .unwrap_or(0.0),
                    y.resolve_with_base(Some(size.height.max(0.0)), 0.0, 0.0)
                        .unwrap_or(0.0),
                    z,
                )),
                TransformKind::Scale { x, y, z } => Mat4::from_scale(Vec3::new(x, y, z)),
                TransformKind::Rotate { x, y, z } => {
                    Mat4::from_rotation_x(x.to_radians())
                        * Mat4::from_rotation_y(y.to_radians())
                        * Mat4::from_rotation_z(z.to_radians())
                }
                TransformKind::Perspective { depth } => {
                    text_css_perspective_matrix(depth.max(0.0001))
                }
                TransformKind::Matrix { matrix } => Mat4::from_cols_array(&matrix),
            };
            transform *= next;
        }
        Some((transform, origin))
    }

    fn compute_transform_matrix(&self) -> Option<Mat4> {
        let (transform, origin) = self.compute_local_transform_payload()?;
        let origin_world = Vec3::new(
            self.layout_state.layout_position.x + origin.x,
            self.layout_state.layout_position.y + origin.y,
            origin.z,
        );
        Some(super::compose_transform_about_origin(
            transform,
            origin_world,
        ))
    }

    /// Shell placement for a node whose geometry is owned by an inline
    /// IFC root: adopt the bounding box so arena hit-testing and bbox
    /// queries see the fragment union, without running a layout pass.
    pub(crate) fn place_as_inline_ifc_owned_box(&mut self, bounds: crate::ui::Rect) {
        self.layout_state.layout_position = Position {
            x: bounds.x,
            y: bounds.y,
        };
        self.layout_state.layout_flow_position = self.layout_state.layout_position;
        self.layout_state.layout_inner_position = self.layout_state.layout_position;
        self.layout_state.layout_size = Size {
            width: bounds.width,
            height: bounds.height,
        };
        self.layout_state.layout_inner_size = self.layout_state.layout_size;
        self.layout_state.should_render = bounds.width > 0.0 && bounds.height > 0.0;
        self.update_resolved_transform();
        // Not where the last `place` left it.
        self.last_layout_placement = None;
        // Mirrors Element::place_as_inline_ifc_owned_box: the install is
        // this node's placement pass, so clear local PLACEMENT dirt here
        // or the subtree aggregate stays dirty every frame.
        self.dirty_flags = self.dirty_flags.without(super::DirtyPassMask::PLACEMENT);
    }

    /// Install per-line geometry from the inline IFC root that owns this
    /// Text node's glyphs. While owned, the Text renders the root-shaped,
    /// source-filtered payload and answers geometry from the installed lines.
    /// `change` is `Translation` when the root installs the same plan again
    /// at a moved origin: the relative paint is unchanged, so no paint damage.
    pub(crate) fn install_inline_ifc_owned_geometry(
        &mut self,
        lines: Vec<TextIfcOwnedLine>,
        carets: TextIfcOwnedCarets,
        paint_input: Arc<InlineIfcTextPassPaintInput>,
        paint_bounds: crate::ui::Rect,
        change: crate::view::node_arena::NodeChange,
    ) {
        let changed = self.inline_ifc_owned.as_deref().is_none_or(|owned| {
            owned.lines.as_ref() != lines.as_slice()
                || !Arc::ptr_eq(&owned.paint_input, &paint_input)
                || owned.paint_bounds != paint_bounds
        });
        if changed && change == crate::view::node_arena::NodeChange::Mutation {
            self.dirty_flags = self.dirty_flags.union(super::DirtyPassMask::PAINT);
        }
        self.inline_ifc_owned = Some(Box::new(TextInlineIfcOwnedState {
            lines: lines.into(),
            carets,
            paint_input,
            paint_bounds,
            snap_point: None,
            spatial_placement: None,
        }));
    }

    /// Whether the text got or lost its transform since the root of its line
    /// placed it, which gives only a text with one a place of its own.
    pub(super) fn is_inline_ifc_placement_stale(&self) -> bool {
        self.inline_ifc_owned.as_ref().is_some_and(|owned| {
            owned.spatial_placement.is_some() == self.transform.list.as_slice().is_empty()
        })
    }

    pub(super) fn set_inline_ifc_spatial_placement(
        &mut self,
        placement: Option<super::SpatialPlacementSnapshot>,
    ) {
        if let Some(owned) = self.inline_ifc_owned.as_mut() {
            owned.spatial_placement = placement;
        }
    }

    /// Keeps the text on the baseline of text around the box it is in, which
    /// meets the pixel grid at `point`.
    pub(super) fn snap_inline_ifc_owned_at(&mut self, point: [f32; 2]) {
        if let Some(owned) = self.inline_ifc_owned.as_mut() {
            owned.snap_point = Some(point);
        }
    }

    pub(crate) fn clear_inline_ifc_owned_geometry(&mut self) {
        if self.inline_ifc_owned.take().is_some() {
            self.dirty_flags = self.dirty_flags.union(super::DirtyPassMask::PAINT);
        }
    }

    fn inline_ifc_owned_lines(&self) -> Option<&[TextIfcOwnedLine]> {
        self.inline_ifc_owned
            .as_deref()
            .map(|owned| owned.lines.as_ref())
    }

    /// The owned lines along with their caret stops.
    fn inline_ifc_owned_carets(&self) -> Option<(&[TextIfcOwnedLine], &TextIfcOwnedCarets)> {
        let owned = self.inline_ifc_owned.as_deref()?;
        Some((owned.lines.as_ref(), &owned.carets))
    }

    fn inline_ifc_owned_paint_input(&self) -> Option<&InlineIfcTextPassPaintInput> {
        self.inline_ifc_owned
            .as_deref()
            .map(|owned| owned.paint_input.as_ref())
    }

    fn inline_ifc_owned_paint_bounds(&self) -> Option<crate::ui::Rect> {
        self.inline_ifc_owned
            .as_deref()
            .map(|owned| owned.paint_bounds)
    }

    /// Loss after an established standalone measure is layout work even when
    /// text/constraints are unchanged. Never-measured Text relies on ordinary
    /// initial dirtiness: an IFC owner can clear that dirtiness during measure
    /// before installing its authoritative payload during placement.
    fn needs_standalone_shaping(&self) -> bool {
        self.inline_ifc_owned.is_none()
            && self.last_layout_constraints.is_some()
            && self.shaped_context.is_none()
    }

    /// The carets of this text's own shaping, for a fixture that installs a
    /// geometry without an inline root.
    #[cfg(test)]
    pub(crate) fn carets_for_test(&self) -> TextIfcOwnedCarets {
        let context = self.shaped_context.as_ref().expect("text is measured");
        let source = context.source_ranges()[0].source;
        TextIfcOwnedCarets {
            carets: Rc::new(context.carets_for_source(source)),
            origin_x: 0.0,
        }
    }

    /// The lines, glyphs and caret stops an inline root gave this text.
    #[cfg(test)]
    pub(crate) fn inline_ifc_owned_geometry_for_test(&self) -> String {
        let owned = self.inline_ifc_owned.as_deref();
        format!(
            "{:?}",
            owned.map(|owned| (
                &owned.lines,
                owned.carets.carets.lines(),
                &owned.paint_input.glyphs,
                owned.paint_bounds,
            ))
        )
    }

    #[cfg(test)]
    pub(crate) fn owned_carets_are_computed_for_test(&self) -> bool {
        let (_, carets) = self.inline_ifc_owned_carets().expect("text is owned");
        carets.carets.is_computed_for_test()
    }

    #[cfg(test)]
    pub(crate) fn inline_ifc_owned_paint_geometry_for_test(
        &self,
    ) -> Option<(crate::ui::Rect, &InlineIfcTextPassPaintInput)> {
        let owned = self.inline_ifc_owned.as_deref()?;
        Some((owned.paint_bounds, owned.paint_input.as_ref()))
    }

    /// Test observation: per visual line owned by an inline IFC root,
    /// the line's text slice and its absolute origin.
    #[cfg(test)]
    pub(crate) fn inline_fragment_positions(&self) -> Vec<(String, Position)> {
        let Some(lines) = self.inline_ifc_owned_lines() else {
            return Vec::new();
        };
        let chars: Vec<char> = self.content.chars().collect();
        lines
            .iter()
            .map(|line| {
                let start = line.char_range.start.min(chars.len());
                let end = line.char_range.end.min(chars.len());
                let content: String = chars[start..end].iter().collect();
                (
                    content,
                    Position {
                        x: line.text_rect.x,
                        y: line.text_rect.y,
                    },
                )
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn line_height_value(&self) -> f32 {
        self.line_height
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn vertical_align(&self) -> crate::style::VerticalAlign {
        self.vertical_align
    }

    #[cfg(test)]
    pub(crate) fn text_wrap(&self) -> crate::style::TextWrap {
        self.text_wrap
    }

    #[cfg(test)]
    pub(crate) fn set_should_render_for_test(&mut self, should_render: bool) {
        self.layout_state.should_render = should_render;
    }

    #[cfg(test)]
    pub(crate) fn clear_prepared_standalone_text_for_test(&mut self) {
        self.shaped_context = None;
        self.dirty_flags = self.dirty_flags.union(super::DirtyPassMask::PAINT);
    }
}

fn text_css_perspective_matrix(depth: f32) -> Mat4 {
    if depth.abs() <= 0.000_001 {
        return Mat4::IDENTITY;
    }
    Mat4::from_cols(
        Vec4::new(1.0, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 1.0, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 1.0, -1.0 / depth),
        Vec4::new(0.0, 0.0, 0.0, 1.0),
    )
}

#[cfg(test)]
pub(crate) use self::measure::measure_text_size;

struct PreparedShadowTextSelectionPayload {
    bounds: crate::view::base_component::Rect,
    ops: Vec<crate::view::paint::DrawRectOp>,
}

fn content_signature(content: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = crate::view::compositor::paint_signature_hasher();
    content.hash(&mut hasher);
    hasher.finish()
}

impl Text {
    fn prepared_shadow_text_selection_payload(
        &self,
        owner: crate::view::node_arena::NodeKey,
        recording_context: &crate::view::paint::PaintRecordingContext,
    ) -> Option<PreparedShadowTextSelectionPayload> {
        let witness = recording_context.text_area_selection?;
        if witness.target_owner != owner
            || witness.target_stable_id != self.node_id
            || !self.is_paint_visible()
        {
            return None;
        }
        let rects = self.local_selection_screen_rects(witness.local_start, witness.local_end);
        let mut ops = Vec::with_capacity(rects.len());
        let mut left = f32::INFINITY;
        let mut top = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        let mut bottom = f32::NEG_INFINITY;
        for rect in rects {
            let params = crate::view::render_pass::draw_rect_pass::RectPassParams {
                position: [rect.x, rect.y],
                size: [rect.width.max(1.0), rect.height.max(1.0)],
                fill_color: witness.fill,
                opacity: 1.0,
                ..Default::default()
            };
            left = left.min(params.position[0]);
            top = top.min(params.position[1]);
            right = right.max(params.position[0] + params.size[0]);
            bottom = bottom.max(params.position[1] + params.size[1]);
            ops.push(crate::view::paint::DrawRectOp {
                params,
                mode: crate::view::render_pass::draw_rect_pass::RectRenderMode::FillOnly,
            });
        }
        if !(right >= left && bottom >= top) {
            return None;
        }
        Some(PreparedShadowTextSelectionPayload {
            bounds: crate::view::base_component::Rect {
                x: left,
                y: top,
                width: right - left,
                height: bottom - top,
            },
            ops,
        })
    }
}

impl ElementTrait for Text {
    fn content_widths(
        &self,
        _arena: &crate::view::node_arena::NodeArena,
    ) -> Option<crate::view::layout::ContentWidths> {
        self.last_layout_constraints?;
        Some(self.intrinsic_content_widths())
    }

    /// Text paints its shaped lines from its own top edge, so the first
    /// line's baseline in layout coordinates is its distance from the top.
    /// Text whose glyphs an inline formatting context root shaped reports
    /// nothing; the root does.
    fn first_baseline(&self, _arena: &crate::view::node_arena::NodeArena) -> Option<f32> {
        if self.inline_ifc_owned.is_some() {
            return None;
        }
        self.last_layout_constraints?;
        self.shaped_context.as_ref()?.first_baseline()
    }

    fn default_role(&self) -> Option<crate::ui::AriaRole> {
        Some(crate::ui::AriaRole::StaticText)
    }

    fn semantic_text(&self) -> Option<crate::ui::SemanticText<'_>> {
        Some(crate::ui::SemanticText::Static(self.content()))
    }

    fn supports_retained_command_replay(&self) -> bool {
        true
    }
    fn stable_id(&self) -> u64 {
        self.node_id
    }

    #[allow(private_interfaces)]
    fn shadow_paint_recording_capability(
        &self,
        _arena: &crate::view::node_arena::NodeArena,
        _deferred_phase_root: bool,
        _recording_context: &crate::view::paint::PaintRecordingContext,
    ) -> super::ShadowPaintRecordingCapability {
        // Empty and culled Text has nothing to draw.
        if self.is_paint_visible() {
            super::ShadowPaintRecordingCapability::Recordable
        } else {
            super::ShadowPaintRecordingCapability::Transparent
        }
    }

    #[allow(private_interfaces)]
    fn record_shadow_paint_metadata_plan(
        &self,
        owner: crate::view::node_arena::NodeKey,
        properties: crate::view::compositor::property_tree::PropertyTreeState,
        _contents_properties: crate::view::compositor::property_tree::PropertyTreeState,
        content_revision: crate::view::paint::PaintContentRevision,
        _arena: &crate::view::node_arena::NodeArena,
        recording_context: &crate::view::paint::PaintRecordingContext,
    ) -> Option<crate::view::paint::PaintNodePlan<crate::view::paint::PaintChunkMetadata>> {
        if recording_context.inside_text_area && !self.is_paint_visible() {
            return None;
        }
        let glyph = self.prepared_shadow_text_payload([0.0, 0.0])?;
        let glyph_bounds = glyph.bounds;
        let selection = self.prepared_shadow_text_selection_payload(owner, &recording_context);
        let glyph_slot = u16::from(recording_context.inside_text_area);
        let mut before_children = Vec::with_capacity(1 + usize::from(selection.is_some()));
        if let Some(selection) = selection {
            before_children.push(crate::view::paint::PaintChunkMetadata {
                frame: crate::view::paint::PaintChunkFrame::Viewport,
                id: crate::view::paint::PaintChunkId {
                    owner,
                    scope: crate::view::paint::PaintPropertyScope::SelfPaint,
                    phase: crate::view::paint::PaintNodePhase::BeforeChildren,
                    slot: 0,
                    role: crate::view::paint::PaintChunkRole::SelectionUnderlay,
                },
                owner,
                bounds: selection.bounds,
                properties,
                content_revision,
                payload_identity: crate::view::paint::PaintPayloadIdentity::prepared_rects(
                    selection.ops.iter(),
                )?,
            });
        }
        before_children.push(crate::view::paint::PaintChunkMetadata {
            frame: crate::view::paint::PaintChunkFrame::Viewport,
            id: crate::view::paint::PaintChunkId {
                owner,
                scope: crate::view::paint::PaintPropertyScope::SelfPaint,
                phase: crate::view::paint::PaintNodePhase::BeforeChildren,
                slot: glyph_slot,
                role: crate::view::paint::PaintChunkRole::TextGlyphs,
            },
            owner,
            bounds: glyph_bounds,
            properties,
            content_revision,
            payload_identity: crate::view::paint::PaintPayloadIdentity::prepared_texts(
                glyph.op.iter(),
            ),
        });
        Some(crate::view::paint::PaintNodePlan {
            before_children,
            after_children: Vec::new(),
        })
    }

    #[allow(private_interfaces)]
    fn record_shadow_paint_artifact_plan(
        &self,
        owner: crate::view::node_arena::NodeKey,
        properties: crate::view::compositor::property_tree::PropertyTreeState,
        _contents_properties: crate::view::compositor::property_tree::PropertyTreeState,
        content_revision: crate::view::paint::PaintContentRevision,
        _arena: &crate::view::node_arena::NodeArena,
        recording_context: &crate::view::paint::PaintRecordingContext,
    ) -> Option<crate::view::paint::PaintNodePlan<crate::view::paint::RecordedChunk>> {
        if recording_context.inside_text_area && !self.is_paint_visible() {
            return None;
        }
        let glyph = self.prepared_shadow_text_payload([0.0, 0.0])?;
        let glyph_bounds = glyph.bounds;
        let selection = self.prepared_shadow_text_selection_payload(owner, &recording_context);
        #[cfg(test)]
        crate::view::paint::note_full_artifact_record();
        let glyph_slot = u16::from(recording_context.inside_text_area);
        let mut before_children = Vec::with_capacity(1 + usize::from(selection.is_some()));
        if let Some(selection) = selection {
            let payload_identity =
                crate::view::paint::PaintPayloadIdentity::prepared_rects(selection.ops.iter())?;
            let ops = selection
                .ops
                .into_iter()
                .map(crate::view::paint::PaintOp::DrawRect)
                .collect::<Vec<_>>();
            before_children.push(crate::view::paint::RecordedChunk {
                metadata: crate::view::paint::PaintChunkMetadata {
                    frame: crate::view::paint::PaintChunkFrame::Viewport,
                    id: crate::view::paint::PaintChunkId {
                        owner,
                        scope: crate::view::paint::PaintPropertyScope::SelfPaint,
                        phase: crate::view::paint::PaintNodePhase::BeforeChildren,
                        slot: 0,
                        role: crate::view::paint::PaintChunkRole::SelectionUnderlay,
                    },
                    owner,
                    bounds: selection.bounds,
                    properties,
                    content_revision,
                    payload_identity,
                },
                ops,
            });
        }
        let payload_identity =
            crate::view::paint::PaintPayloadIdentity::prepared_texts(glyph.op.iter());
        let ops = glyph
            .op
            .iter()
            .cloned()
            .map(crate::view::paint::PaintOp::PreparedText)
            .collect::<Vec<_>>();
        before_children.push(crate::view::paint::RecordedChunk {
            metadata: crate::view::paint::PaintChunkMetadata {
                frame: crate::view::paint::PaintChunkFrame::Viewport,
                id: crate::view::paint::PaintChunkId {
                    owner,
                    scope: crate::view::paint::PaintPropertyScope::SelfPaint,
                    phase: crate::view::paint::PaintNodePhase::BeforeChildren,
                    slot: glyph_slot,
                    role: crate::view::paint::PaintChunkRole::TextGlyphs,
                },
                owner,
                bounds: glyph_bounds,
                properties,
                content_revision,
                payload_identity,
            },
            ops,
        });
        Some(crate::view::paint::PaintNodePlan {
            before_children,
            after_children: Vec::new(),
        })
    }

    #[allow(private_interfaces)]
    fn record_shadow_paint_metadata(
        &self,
        owner: crate::view::node_arena::NodeKey,
        properties: crate::view::compositor::property_tree::PropertyTreeState,
        content_revision: crate::view::paint::PaintContentRevision,
        _arena: &crate::view::node_arena::NodeArena,
        recording_context: &crate::view::paint::PaintRecordingContext,
    ) -> Option<crate::view::paint::PaintChunkMetadata> {
        if recording_context.inside_text_area && !self.is_paint_visible() {
            return None;
        }
        let payload = self.prepared_shadow_text_payload([0.0, 0.0])?;
        let payload_bounds = payload.bounds;
        Some(crate::view::paint::PaintChunkMetadata {
            frame: crate::view::paint::PaintChunkFrame::Viewport,
            id: crate::view::paint::PaintChunkId {
                owner,
                scope: crate::view::paint::PaintPropertyScope::SelfPaint,
                phase: crate::view::paint::PaintNodePhase::BeforeChildren,
                slot: 0,
                role: crate::view::paint::PaintChunkRole::TextGlyphs,
            },
            owner,
            bounds: payload_bounds,
            properties,
            content_revision,
            payload_identity: crate::view::paint::PaintPayloadIdentity::prepared_texts(
                payload.op.iter(),
            ),
        })
    }

    #[allow(private_interfaces)]
    fn record_shadow_paint_artifact(
        &self,
        owner: crate::view::node_arena::NodeKey,
        properties: crate::view::compositor::property_tree::PropertyTreeState,
        content_revision: crate::view::paint::PaintContentRevision,
        _arena: &crate::view::node_arena::NodeArena,
        recording_context: &crate::view::paint::PaintRecordingContext,
    ) -> Option<crate::view::paint::RecordedChunk> {
        if recording_context.inside_text_area && !self.is_paint_visible() {
            return None;
        }
        let payload = self.prepared_shadow_text_payload([0.0, 0.0])?;
        let payload_bounds = payload.bounds;
        #[cfg(test)]
        crate::view::paint::note_full_artifact_record();
        let payload_identity =
            crate::view::paint::PaintPayloadIdentity::prepared_texts(payload.op.iter());
        let ops = payload
            .op
            .iter()
            .cloned()
            .map(crate::view::paint::PaintOp::PreparedText)
            .collect::<Vec<_>>();
        Some(crate::view::paint::RecordedChunk {
            metadata: crate::view::paint::PaintChunkMetadata {
                frame: crate::view::paint::PaintChunkFrame::Viewport,
                id: crate::view::paint::PaintChunkId {
                    owner,
                    scope: crate::view::paint::PaintPropertyScope::SelfPaint,
                    phase: crate::view::paint::PaintNodePhase::BeforeChildren,
                    slot: 0,
                    role: crate::view::paint::PaintChunkRole::TextGlyphs,
                },
                owner,
                bounds: payload_bounds,
                properties,
                content_revision,
                payload_identity,
            },
            ops,
        })
    }

    fn box_model_snapshot(&self) -> BoxModelSnapshot {
        BoxModelSnapshot {
            node_id: self.node_id,
            parent_id: self.parent_id,
            x: self.layout_state.layout_position.x,
            y: self.layout_state.layout_position.y,
            width: self.layout_state.layout_size.width,
            height: self.layout_state.layout_size.height,
            border_radius: 0.0,
            should_render: self.layout_state.should_render,
        }
    }

    fn is_backface_culled(&self) -> bool {
        self.backface_culled
    }

    fn ignores_pointer(&self) -> bool {
        self.ignore_pointer
    }

    fn placement_eligibility_metadata(
        &self,
    ) -> crate::view::node_arena::PlacementEligibilityMetadata {
        // A standalone Text leaf renders its glyphs relative to
        // `layout_position` at draw time (see `text/render.rs`), so a pure
        // ancestor move is correctly handled by `translate_in_place`. An
        // inline-IFC-owned Text installs absolute glyph boxes instead, but
        // such a Text always sits under an inline Element root that is
        // itself non-translatable, so the whole subtree falls back there.
        crate::view::node_arena::PlacementEligibilityMetadata::empty()
    }

    fn last_placement(&self) -> Option<crate::view::base_component::LayoutPlacement> {
        self.last_layout_placement
    }

    fn translate_in_place(&mut self, dx: f32, dy: f32) {
        let shift = |p: &mut crate::view::base_component::Position| {
            p.x += dx;
            p.y += dy;
        };
        shift(&mut self.layout_state.layout_position);
        shift(&mut self.layout_state.layout_inner_position);
        shift(&mut self.layout_state.layout_flow_position);
        shift(&mut self.layout_state.layout_flow_inner_position);
        if let Some(placement) = self.last_layout_placement.as_mut() {
            placement.parent_x += dx;
            placement.parent_y += dy;
        }
        self.update_resolved_transform();
    }

    fn parent_id(&self) -> Option<u64> {
        self.parent_id
    }

    fn set_parent_id(&mut self, parent_id: Option<u64>) {
        self.parent_id = parent_id;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    // Phase B: snapshot_state / restore_state removed (see ElementTrait def).

    fn retained_paint_properties(&self) -> super::RetainedPaintProperties {
        super::RetainedPaintProperties {
            opacity: self.opacity,
            ..Default::default()
        }
    }

    fn opacity_is_animating(&self) -> bool {
        self.opacity_is_animating
    }

    fn has_active_animator(&self) -> bool {
        false
    }

    fn retained_paint_signature(&self) -> u64 {
        // Relative geometry only, as for Element: the property tree carries
        // the layout frame's position.
        let mut hasher = crate::view::compositor::paint_signature_hasher();
        self.layout_state.should_render.hash(&mut hasher);
        self.backface_culled.hash(&mut hasher);
        self.content_hash.hash(&mut hasher);
        self.drawn_color().hash(&mut hasher);
        self.font_families.hash(&mut hasher);
        self.font_size.to_bits().hash(&mut hasher);
        self.line_height.to_bits().hash(&mut hasher);
        self.font_weight.hash(&mut hasher);
        self.font_variant.hash(&mut hasher);
        self.align.hash(&mut hasher);
        self.resolved_transform.is_some().hash(&mut hasher);
        if let Some(matrix) = self.resolved_transform.as_deref() {
            for value in matrix.to_cols_array() {
                value.to_bits().hash(&mut hasher);
            }
        }
        (self.text_wrap == TextWrap::Wrap).hash(&mut hasher);
        self.layout_state
            .layout_size
            .width
            .max(0.0)
            .to_bits()
            .hash(&mut hasher);
        self.layout_state
            .layout_size
            .height
            .max(0.0)
            .to_bits()
            .hash(&mut hasher);
        let origin = self.layout_state.layout_position;
        let owned_lines = self.inline_ifc_owned_lines().unwrap_or(&[]);
        for line in owned_lines {
            (line.rect.x - origin.x).to_bits().hash(&mut hasher);
            (line.rect.y - origin.y).to_bits().hash(&mut hasher);
            line.rect.width.to_bits().hash(&mut hasher);
            line.rect.height.to_bits().hash(&mut hasher);
            line.char_range.start.hash(&mut hasher);
            line.char_range.end.hash(&mut hasher);
        }
        if let Some(bounds) = self.inline_ifc_owned_paint_bounds() {
            (bounds.x - origin.x).to_bits().hash(&mut hasher);
            (bounds.y - origin.y).to_bits().hash(&mut hasher);
            bounds.width.to_bits().hash(&mut hasher);
            bounds.height.to_bits().hash(&mut hasher);
        }
        hasher.finish()
    }

    fn retained_paint_signature_is_complete(&self) -> bool {
        true
    }

    fn has_retained_transform_surface(&self) -> bool {
        self.resolved_transform.is_some()
    }

    fn paint_snap_points(
        &self,
        _arena: &crate::view::node_arena::NodeArena,
    ) -> [Option<[f32; 2]>; 2] {
        let owned = self.inline_ifc_owned.as_deref();
        [owned.and_then(|owned| owned.snap_point), None]
    }

    fn compositor_local_transform_snapshot(&self) -> Option<super::LocalTransformSnapshot> {
        self.compute_local_transform_payload()
            .map(|(matrix, origin)| super::LocalTransformSnapshot::from_parts(matrix, origin))
    }

    fn compositor_spatial_placement_snapshot(&self) -> Option<super::SpatialPlacementSnapshot> {
        if let Some(owned) = &self.inline_ifc_owned {
            return owned.spatial_placement;
        }
        let _placement = self.last_layout_placement?;
        Some(super::SpatialPlacementSnapshot::new(
            super::SpatialPositionReferenceSnapshot::LayoutParent(self.parent_id),
            [self.position.x, self.position.y],
            [
                self.layout_state.layout_position.x,
                self.layout_state.layout_position.y,
            ],
            [0.0, 0.0],
        ))
    }

    fn dirty_observation_is_tracked(&self) -> bool {
        // Clearing the flags does not clear those derived from lost shaping.
        !self.needs_standalone_shaping()
    }

    fn local_dirty_flags(&self) -> super::DirtyFlags {
        if self.needs_standalone_shaping() {
            self.dirty_flags
                .union(super::DirtyFlags::LAYOUT)
                .union(super::DirtyFlags::RESOURCE)
        } else {
            self.dirty_flags
        }
    }

    fn clear_local_dirty_flags(&mut self, flags: super::DirtyFlags) {
        self.dirty_flags = self.dirty_flags.without(flags);
    }

    fn apply_inherited(&mut self, inherited: &crate::view::renderer_adapter::StyleCascadeContext) {
        // A recascade hands this Text a fresh inherited color; an ancestor
        // still animating passes its color down again on its next sample.
        self.set_inherited_color_override(None);
        Text::apply_inherited(self, inherited);
    }

    fn build_children(
        &self,
        _node: &crate::ui::RsxElementNode,
        _path: &[u64],
        _global_path: Option<&crate::view::renderer_adapter::GlobalNodePath>,
        _inherited: &crate::view::renderer_adapter::StyleCascadeContext,
    ) -> Result<Vec<crate::view::renderer_adapter::ElementDescriptor>, String> {
        // Text is a descriptor leaf: its RSX children collapse into
        // the host's String content (assembled by the cold path /
        // schema render via `append_text_children`).
        Ok(Vec::new())
    }

    fn ingest_props(&mut self, node: &crate::ui::RsxElementNode) -> Result<(), String> {
        Text::ingest_props_impl(self, node)
    }

    fn prop_preserves_child_identity(&self, _name: &str) -> bool {
        true
    }

    fn apply_prop(
        &mut self,
        arena: &mut crate::view::node_arena::NodeArena,
        self_key: crate::view::node_arena::NodeKey,
        ctx: &crate::view::fiber_work::ApplyContext<'_>,
        name: &'static str,
        value: crate::ui::PropValue,
    ) -> crate::view::fiber_work::PropApplyOutcome {
        Text::apply_prop_impl(self, arena, self_key, ctx, name, value)
    }

    fn reset_prop(
        &mut self,
        arena: &mut crate::view::node_arena::NodeArena,
        self_key: crate::view::node_arena::NodeKey,
        ctx: &crate::view::fiber_work::ApplyContext<'_>,
        name: &'static str,
    ) -> crate::view::fiber_work::PropApplyOutcome {
        Text::reset_prop_impl(self, arena, self_key, ctx, name)
    }
}
