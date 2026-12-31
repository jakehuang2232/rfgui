//! What a `TextArea` draws, from the back to the front: the selection, its
//! text, the projections and atoms, which are children, and the caret.

use std::time::Duration;

use crate::style::ColorLike;
use crate::ui::Rect;
use crate::view::base_component::DirtyFlags;
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::render_pass::draw_rect_pass::{RectPassParams, RectRenderMode};
use crate::view::render_pass::text_pass::{
    TextPassPreparedFragment, TextPassPreparedParams, UNTINTED,
};

use super::inline_ifc::TextAreaUnifiedIfcSourceKind;
use super::projection::{Piece, projection_text};
use super::{TextArea, TextAreaProjectionSegment};
use crate::view::base_component::{Text, host_element};

const CARET_BLINK_PERIOD: Duration = Duration::from_millis(1060);
const CARET_BLINK_VISIBLE: Duration = Duration::from_millis(530);
const CARET_WIDTH: f32 = 1.0;

pub(super) struct PlainTextAreaPaintPayload {
    pub(super) glyph_bounds: crate::view::base_component::Rect,
    /// The text around the part of the content that shows.
    pub(super) glyph_op: Option<crate::view::paint::PreparedTextOp>,
    pub(super) selection: Option<PlainTextAreaSelectionPayload>,
    pub(super) decoration: Option<PlainTextAreaDecorationPayload>,
    pub(super) caret: Option<PlainTextAreaCaretPayload>,
    /// With the view they lie in.
    pub(super) scrollbars: Option<(
        crate::view::base_component::Rect,
        Vec<crate::view::paint::DrawRectOp>,
    )>,
}

pub(super) struct PlainTextAreaSelectionPayload {
    pub(super) bounds: crate::view::base_component::Rect,
    pub(super) ops: Vec<crate::view::paint::DrawRectOp>,
}

pub(super) struct PlainTextAreaDecorationPayload {
    pub(super) bounds: crate::view::base_component::Rect,
    pub(super) ops: Vec<crate::view::paint::DrawRectOp>,
}

pub(super) struct PlainTextAreaCaretPayload {
    pub(super) bounds: crate::view::base_component::Rect,
    pub(super) op: crate::view::paint::DrawRectOp,
}

/// A fill rect, unless any of its values is not finite.
fn fill_rect_op(params: RectPassParams) -> Option<crate::view::paint::DrawRectOp> {
    params
        .position
        .iter()
        .chain(params.size.iter())
        .chain(params.fill_color.iter())
        .all(|value| value.is_finite())
        .then_some(crate::view::paint::DrawRectOp {
            params,
            mode: RectRenderMode::FillOnly,
        })
}

impl TextArea {
    fn plain_selection_range(&self) -> Option<std::ops::Range<usize>> {
        let content_chars = self.content.chars().count();
        let anchor = self.selection_anchor_char?.min(content_chars);
        let focus = self.selection_focus_char?.min(content_chars);
        (anchor != focus).then(|| anchor.min(focus)..anchor.max(focus))
    }

    /// The chars that `child` shows, if it is a projection.
    fn projection_range(
        &self,
        child: NodeKey,
        arena: &NodeArena,
    ) -> Option<std::ops::Range<usize>> {
        let node = arena.get(child)?;
        let segment = node.element.as_any();
        let range = segment
            .downcast_ref::<TextAreaProjectionSegment>()?
            .char_range();
        (!self.holds_atom(&range)).then_some(range)
    }

    /// The IME preedit when the caret sits inside the projection of `range`,
    /// whose realized Text then carries the inserted characters.
    fn projection_preedit_witness(
        &self,
        arena: &NodeArena,
        projection_owner: NodeKey,
        range: std::ops::Range<usize>,
    ) -> Option<crate::view::paint::PaintTextPreeditWitness> {
        let cursor = self.cursor_char;
        if self.ime_preedit.is_empty() || !range.contains(&cursor) {
            return None;
        }
        let target_owner = projection_text(arena, projection_owner)?;
        let target = arena.get(target_owner)?;
        let text = target.element.as_any().downcast_ref::<Text>()?;
        let target_stable_id = target.element.stable_id();
        let local_start_char = cursor - range.start;
        let local_end_char = local_start_char.saturating_add(self.ime_preedit.chars().count());
        let content = text.content();
        let target_start_byte = super::edit::byte_index_at_char(content, local_start_char);
        let target_end_byte = super::edit::byte_index_at_char(content, local_end_char);
        let target_caret_byte = target_start_byte.saturating_add(preedit_caret_byte_offset(
            self.ime_preedit.as_str(),
            self.ime_preedit_cursor,
        ));
        let target_caret_char = content
            .get(..target_caret_byte)
            .map_or(local_end_char, |prefix| prefix.chars().count());
        Some(crate::view::paint::PaintTextPreeditWitness {
            projection_owner,
            target_owner,
            target_stable_id,
            local_start_char,
            local_end_char,
            target_start_byte,
            target_end_byte,
            target_caret_byte,
            target_caret_char,
        })
    }

    /// The content's origin: its box scrolled by the current offset.
    fn plain_content_origin(&self) -> [f32; 2] {
        [
            self.layout_state.layout_position.x - self.scroll_x,
            self.layout_state.layout_position.y - self.scroll_y,
        ]
    }

    /// The unified package layout realized for the current content.
    fn plain_unified_package(
        &self,
    ) -> Option<std::cell::Ref<'_, super::inline_ifc::TextAreaUnifiedIfcRootPackage>> {
        self.strictly_current_unified_inline_ifc_render_package()
    }

    /// The part of the selection inside the projection `child`, delegated to
    /// the Text it realizes. Asked for every child, so it must look at nothing
    /// that grows with the content.
    pub(super) fn projection_selection_witness_for_child(
        &self,
        child: NodeKey,
        arena: &NodeArena,
    ) -> Option<crate::view::paint::PaintTextSelectionWitness> {
        let (anchor, focus) = self.selection_anchor_char.zip(self.selection_focus_char)?;
        let (start, end) = (anchor.min(focus), anchor.max(focus));
        if start == end {
            return None;
        }
        let range = self.projection_range(child, arena)?;
        if end <= range.start || start >= range.end {
            return None;
        }
        let target_owner = projection_text(arena, child)?;
        let target_stable_id = arena.get(target_owner)?.element.stable_id();
        Some(crate::view::paint::PaintTextSelectionWitness {
            target_owner,
            target_stable_id,
            local_start: start.saturating_sub(range.start),
            local_end: end.min(range.end) - range.start,
            fill: self.selection_background_color.to_rgba_f32(),
        })
    }

    /// Whether `child` is a projection or an atom that nothing can show of,
    /// where the content is scrolled to. Asked for every child, as
    /// [`Self::projection_selection_witness_for_child`].
    pub(super) fn is_out_of_band(&self, child: NodeKey, arena: &NodeArena) -> bool {
        let Some(node) = arena.get(child) else {
            return false;
        };
        if !node.element.as_any().is::<TextAreaProjectionSegment>() {
            return false;
        }
        let shown = node.element.box_model_snapshot();
        let top = shown.y - self.plain_content_origin()[1];
        if self.shown_band.start <= top + shown.height && top <= self.shown_band.end {
            return false;
        }
        // Those may show elsewhere than at their place in the text.
        !node.element.children().iter().any(|&key| {
            arena.get(key).is_some_and(|node| {
                let host = node.element.as_ref();
                host.has_retained_transform_surface()
                    || host.lets_out_descendant()
                    || host_element(host).is_some_and(|element| {
                        element.has_moved_descendant() || element.lets_overflow_out()
                    })
            })
        })
    }

    /// The IME preedit inside the projection `child`. Asked for every child,
    /// as [`Self::projection_selection_witness_for_child`].
    pub(super) fn projection_preedit_witness_for_child(
        &self,
        child: NodeKey,
        arena: &NodeArena,
    ) -> Option<crate::view::paint::PaintTextPreeditWitness> {
        if self.ime_preedit.is_empty() {
            return None;
        }
        let range = self.projection_range(child, arena)?;
        self.projection_preedit_witness(arena, child, range)
    }

    fn selection_payload(
        &self,
        package: &super::inline_ifc::TextAreaUnifiedIfcRootPackage,
        range: std::ops::Range<usize>,
        origin: [f32; 2],
    ) -> Option<PlainTextAreaSelectionPayload> {
        let fill = self.selection_background_color.to_rgba_f32();
        let ops = package
            .selection_rects_for_char_range(range)
            .into_iter()
            .filter_map(|rect| {
                fill_rect_op(RectPassParams {
                    position: [origin[0] + rect.x, origin[1] + rect.y],
                    size: [rect.width.max(1.0), rect.height.max(1.0)],
                    fill_color: fill,
                    opacity: 1.0,
                    ..Default::default()
                })
            })
            .collect::<Vec<_>>();
        let bounds = draw_rect_union(&ops)?;
        Some(PlainTextAreaSelectionPayload { bounds, ops })
    }

    /// Covers the atoms in the selection: one is a single object, which may
    /// hide what is painted behind it.
    fn selected_atom_ops(
        &self,
        package: &super::inline_ifc::TextAreaUnifiedIfcRootPackage,
        selection: std::ops::Range<usize>,
        origin: [f32; 2],
    ) -> Vec<crate::view::paint::DrawRectOp> {
        let fill = self.selection_background_color.to_rgba_f32();
        package
            .atom_rects_in(selection)
            .into_iter()
            .filter_map(|rect| {
                fill_rect_op(RectPassParams {
                    position: [origin[0] + rect.x, origin[1] + rect.y],
                    size: [rect.width.max(1.0), rect.height.max(1.0)],
                    fill_color: fill,
                    opacity: 1.0,
                    ..Default::default()
                })
            })
            .collect()
    }

    fn preedit_decoration_payload(
        &self,
        package: &super::inline_ifc::TextAreaUnifiedIfcRootPackage,
        origin: [f32; 2],
    ) -> Option<PlainTextAreaDecorationPayload> {
        if self.ime_preedit.is_empty() {
            return None;
        }
        let fill = self.color.to_rgba_f32();
        #[cfg(test)]
        let test_offset = self.preedit_underline_test_offset;
        #[cfg(not(test))]
        let test_offset = [0.0; 2];
        let ops = package
            .preedit_underline_rects()
            .into_iter()
            .filter_map(|rect| {
                fill_rect_op(RectPassParams {
                    position: [
                        origin[0] + rect.x + test_offset[0],
                        origin[1] + rect.y + rect.height.max(1.0) - 1.0 + test_offset[1],
                    ],
                    size: [rect.width.max(1.0), 1.0],
                    fill_color: fill,
                    opacity: 1.0,
                    ..Default::default()
                })
            })
            .collect::<Vec<_>>();
        let bounds = draw_rect_union(&ops)?;
        Some(PlainTextAreaDecorationPayload { bounds, ops })
    }

    fn projection_preedit_decoration_payload(
        &self,
        arena: &NodeArena,
        witness: crate::view::paint::PaintTextPreeditWitness,
        paint_offset: [f32; 2],
    ) -> Option<PlainTextAreaDecorationPayload> {
        let target = arena.get(witness.target_owner)?;
        let text = target.element.as_any().downcast_ref::<Text>()?;
        let rects =
            text.local_selection_screen_rects(witness.local_start_char, witness.local_end_char);
        drop(target);
        let fill = self.color.to_rgba_f32();
        #[cfg(test)]
        let test_offset = self.preedit_underline_test_offset;
        #[cfg(not(test))]
        let test_offset = [0.0; 2];
        let ops = rects
            .into_iter()
            .filter_map(|rect| {
                fill_rect_op(RectPassParams {
                    position: [
                        rect.x + paint_offset[0] + test_offset[0],
                        rect.y + rect.height.max(1.0) - 1.0 + paint_offset[1] + test_offset[1],
                    ],
                    size: [rect.width.max(1.0), 1.0],
                    fill_color: fill,
                    opacity: 1.0,
                    ..Default::default()
                })
            })
            .collect::<Vec<_>>();
        let bounds = draw_rect_union(&ops)?;
        Some(PlainTextAreaDecorationPayload { bounds, ops })
    }

    fn caret_draw_rect_payload(
        &self,
        arena: &NodeArena,
        paint_offset: [f32; 2],
    ) -> Option<PlainTextAreaCaretPayload> {
        if !self.should_draw_caret() {
            return None;
        }
        let (x, y, line_height) = self.shown_caret_position(arena)?;
        let op = fill_rect_op(RectPassParams {
            position: [x + paint_offset[0], y + paint_offset[1]],
            size: [CARET_WIDTH, line_height.max(1.0)],
            fill_color: self.color.to_rgba_f32(),
            opacity: 1.0,
            ..Default::default()
        })?;
        Some(PlainTextAreaCaretPayload {
            bounds: crate::view::base_component::Rect {
                x: op.params.position[0],
                y: op.params.position[1],
                width: op.params.size[0],
                height: op.params.size[1],
            },
            op,
        })
    }

    /// What this TextArea draws itself, with its content placed at
    /// `effective_offset`: the owner's paint offset after its own and its
    /// content anchor's snaps. Recording passes zero; drawing applies
    /// those snaps.
    pub(super) fn prepared_plain_shadow_text_payload(
        &self,
        arena: &NodeArena,
        effective_offset: [f32; 2],
    ) -> PlainTextAreaPaintPayload {
        let content_origin = self.plain_content_origin();
        let origin = [
            content_origin[0] + effective_offset[0],
            content_origin[1] + effective_offset[1],
        ];
        let mut payload = PlainTextAreaPaintPayload {
            glyph_bounds: crate::view::base_component::Rect {
                x: origin[0],
                y: origin[1],
                width: 0.0,
                height: 0.0,
            },
            glyph_op: None,
            selection: None,
            decoration: None,
            caret: self.caret_draw_rect_payload(arena, effective_offset),
            scrollbars: self.scrollbar_payload(effective_offset),
        };
        let Some(package) = self.plain_unified_package() else {
            return payload;
        };
        // Root-owned selection rects cover the text of the text area. Projection
        // intersections are delegated independently to each realized child
        // through `PaintTextSelectionWitness`, so a selection may cross any
        // number of projection boundaries without double painting.
        let drawn = package.paragraphs_in_band(&self.shown_band);
        let selected = self.plain_selection_range().and_then(|selection| {
            let shown = package.chars_of(&drawn);
            let selected = selection.start.max(shown.start)..selection.end.min(shown.end);
            (!selected.is_empty()).then_some(selected)
        });
        payload.selection = selected
            .clone()
            .and_then(|selected| self.selection_payload(&package, selected, origin));
        let projection_preedit = self
            .projection_at_cursor()
            .and_then(|(owner, range)| self.projection_preedit_witness(arena, owner, range));
        payload.decoration = match projection_preedit {
            Some(witness) => {
                self.projection_preedit_decoration_payload(arena, witness, effective_offset)
            }
            None => self.preedit_decoration_payload(&package, origin),
        };
        let mut atoms = selected.map_or_else(Vec::new, |selected| {
            self.selected_atom_ops(&package, selected, origin)
        });
        if !atoms.is_empty() {
            atoms.extend(payload.decoration.take().into_iter().flat_map(|it| it.ops));
            payload.decoration = draw_rect_union(&atoms)
                .map(|bounds| PlainTextAreaDecorationPayload { bounds, ops: atoms });
        }
        let Some(text) = package.drawn_text(drawn) else {
            return payload;
        };
        if text.glyphs.glyphs.is_empty() {
            return payload;
        }
        let origin = [origin[0], origin[1] + text.top];
        let (size, [above, below, beside]) = (text.size, text.overhang);
        payload.glyph_op = crate::view::paint::PreparedTextOp::new(TextPassPreparedParams {
            staging_input: text.glyphs.clone(),
            fragments: vec![TextPassPreparedFragment {
                origin,
                size,
                overhang: text.overhang,
                color: UNTINTED,
            }],
            scissor_rect: None,
            stencil_clip_id: None,
        });
        payload.glyph_bounds = crate::view::base_component::Rect {
            x: origin[0] - beside,
            y: origin[1] - above,
            width: beside + size[0] + beside,
            height: above + size[1] + below,
        };
        payload
    }

    pub(super) fn caret_animation_frame_request(
        &self,
        now: crate::time::Instant,
    ) -> crate::view::base_component::AnimationFrameRequest {
        use crate::view::base_component::AnimationFrameRequest;
        if !self.is_focused || !self.layout_state.should_render {
            return AnimationFrameRequest::None;
        }
        let Some(epoch) = self.caret_blink_epoch else {
            return AnimationFrameRequest::NextFrame;
        };
        let elapsed = now.saturating_duration_since(epoch);
        let phase = Duration::from_nanos(
            (elapsed.as_nanos() % CARET_BLINK_PERIOD.as_nanos()) as u64,
        );
        // State may have been reset after the pre-layout tick. Paint that
        // state before sleeping through another blink interval.
        if self.caret_visible != (phase < CARET_BLINK_VISIBLE) {
            return AnimationFrameRequest::NextFrame;
        }
        let remaining = if phase < CARET_BLINK_VISIBLE {
            CARET_BLINK_VISIBLE - phase
        } else {
            CARET_BLINK_PERIOD - phase
        };
        AnimationFrameRequest::At(now + remaining)
    }

    pub(super) fn tick_caret_blink(&mut self, now: crate::time::Instant) -> DirtyFlags {
        if !self.is_focused || !self.layout_state.should_render {
            self.caret_blink_epoch = None;
            if self.caret_visible {
                self.caret_visible = false;
                self.dirty_flags = self.dirty_flags.union(DirtyFlags::PAINT);
                return DirtyFlags::PAINT;
            }
            return DirtyFlags::NONE;
        }

        let Some(epoch) = self.caret_blink_epoch else {
            self.caret_blink_epoch = Some(now);
            if !self.caret_visible {
                self.caret_visible = true;
                self.dirty_flags = self.dirty_flags.union(DirtyFlags::PAINT);
                return DirtyFlags::PAINT;
            }
            return DirtyFlags::NONE;
        };
        let elapsed = now.duration_since(epoch).as_millis();
        let next_visible =
            (elapsed % CARET_BLINK_PERIOD.as_millis()) < CARET_BLINK_VISIBLE.as_millis();
        if next_visible == self.caret_visible {
            return DirtyFlags::NONE;
        }
        self.caret_visible = next_visible;
        self.dirty_flags = self.dirty_flags.union(DirtyFlags::PAINT);
        DirtyFlags::PAINT
    }

    /// Caret paint is a pure read of viewport-ticked retained state.
    pub(super) fn should_draw_caret(&self) -> bool {
        self.is_focused && self.layout_state.should_render && self.caret_visible
    }

    /// Where the caret is drawn and scrolled to. Text that wraps ends inside
    /// the content: only spaces reach out of it, and the caret after them
    /// waits at the edge.
    pub(super) fn shown_caret_position(&self, arena: &NodeArena) -> Option<(f32, f32, f32)> {
        let (x, y, height) = self.caret_screen_position(arena)?;
        if !self.auto_wrap {
            return Some((x, y, height));
        }
        let width = self
            .viewport_size
            .width
            .max(self.layout_state.content_size.width);
        let left = self.layout_state.layout_position.x - self.scroll_x;
        Some((x.min(left + (width - 1.0).max(0.0)), y, height))
    }

    /// Resolve `cursor_char` to a screen-space `(x, y_top, line_height)`: the
    /// stop its paragraph has there, or the glyphs of the projection it is in.
    /// Without any text it is at TextArea's own layout origin.
    pub(crate) fn caret_screen_position(&self, arena: &NodeArena) -> Option<(f32, f32, f32)> {
        if self.shown.pieces.is_empty() {
            return Some((
                self.layout_state.layout_position.x,
                self.layout_state.layout_position.y,
                self.font_size.max(1.0) * self.line_height,
            ));
        }

        // The package has the stops of the text in the other projections.
        let projection = self.projection_at_cursor().filter(|&(key, _)| {
            self.unified_inline_ifc_render_package(arena)
                .and_then(|package| package.kind_of_child(key))
                != Some(TextAreaUnifiedIfcSourceKind::Projection)
        });
        let cursor_host_is_projection = projection.is_some();
        // The ends belong to the stops of its box.
        let cursor_inside_projection = projection
            .as_ref()
            .is_some_and(|(_, range)| range.start < self.cursor_char);
        let origin_x = self.layout_state.layout_position.x - self.scroll_x;
        let origin_y = self.layout_state.layout_position.y - self.scroll_y;
        if let Some(package) = self.unified_inline_ifc_render_package(arena) {
            let on_screen = |geometry: super::inline_ifc::TextAreaUnifiedIfcCaretGeometry| {
                (
                    origin_x + geometry.x,
                    origin_y + geometry.y_top,
                    geometry.height,
                )
            };
            if let Some(geometry) = package.preedit_caret_geometry_for_char(self.cursor_char) {
                return Some(on_screen(geometry));
            }
            // A cursor strictly inside a projection renders from the
            // chip's real inner glyphs (below); the navigation map only
            // has proportional rect-fraction stops there, which drift
            // off the rendered chip text.
            if !(cursor_host_is_projection && !self.ime_preedit.is_empty())
                && !cursor_inside_projection
                && let Some(geometry) =
                    package.caret_geometry_for_char(self.cursor_char, self.cursor_affinity)
            {
                return Some(on_screen(geometry));
            }
        }

        // A box: the glyph coordinates of the text in it.
        if let Some((key, range)) = &projection {
            let local_char = self.projection_caret_local_char(range.start, range.len());
            let found = glyph_caret_in_projection(arena, *key, local_char, self.cursor_affinity);
            if found.is_some() {
                return found;
            }
        }
        // Nowhere in it: at its box.
        let at = |range: &std::ops::Range<usize>| range.contains(&self.cursor_char);
        let key = self.children[self.child_char_ranges.iter().position(at)?];
        let snap = arena.with_element_taken_ref(key, |el, _| el.box_model_snapshot())?;
        let line_h = self.font_size.max(1.0) * self.line_height;
        Some((snap.x, snap.y, snap.height.max(line_h).max(1.0)))
    }

    fn projection_caret_local_char(
        &self,
        projection_start: usize,
        projection_span: usize,
    ) -> usize {
        let base = self
            .cursor_char
            .saturating_sub(projection_start)
            .min(projection_span);
        if self.ime_preedit.is_empty() {
            return base;
        }
        base + preedit_cursor_char_offset(self.ime_preedit.as_str(), self.ime_preedit_cursor)
    }

    /// The underlines of what is composed, in screen coords. When the caret sits inside a projection,
    /// TextArea only draws the IME underline overlay inside the projection;
    /// the projection remains responsible for text rendering.
    fn preedit_underline_screen_rects(&self, arena: &NodeArena) -> Vec<Rect> {
        if let Some(package) = self.unified_inline_ifc_render_package(arena) {
            let origin_x = self.layout_state.layout_position.x - self.scroll_x;
            let origin_y = self.layout_state.layout_position.y - self.scroll_y;
            let rects = package
                .preedit_underline_rects()
                .into_iter()
                .map(|rect| Rect {
                    x: origin_x + rect.x,
                    y: origin_y + rect.y,
                    width: rect.width,
                    height: rect.height,
                })
                .collect::<Vec<_>>();
            if !rects.is_empty() {
                return rects;
            }
        }

        if !self.ime_preedit.is_empty()
            && let Some(rects) = self.projection_preedit_underline_screen_rects(arena)
        {
            return rects;
        }

        Vec::new()
    }

    fn projection_preedit_underline_screen_rects(&self, arena: &NodeArena) -> Option<Vec<Rect>> {
        let preedit_chars = self.ime_preedit.chars().count();
        if preedit_chars == 0 {
            return None;
        }
        let (key, range) = self.projection_at_cursor()?;
        let local_start = self.clamp_char(self.cursor_char) - range.start;
        let local_end = local_start + preedit_chars;
        if let Some(rects) = glyph_selection_rects_in_projection(arena, key, local_start, local_end)
        {
            let underlines = rects
                .into_iter()
                .map(|rect| Rect {
                    x: rect.x,
                    y: rect.y + rect.height.max(1.0) - 1.0,
                    width: rect.width.max(1.0),
                    height: 1.0,
                })
                .collect::<Vec<_>>();
            if !underlines.is_empty() {
                return Some(underlines);
            }
        }

        let local_caret = self.projection_caret_local_char(range.start, range.len());
        let (x, y, line_h) =
            glyph_caret_in_projection(arena, key, local_caret, self.cursor_affinity)?;
        let width = (self.font_size.max(1.0) * 0.6 * preedit_chars as f32).max(1.0);
        Some(vec![Rect {
            x,
            y: y + line_h.max(1.0) - 1.0,
            width,
            height: 1.0,
        }])
    }

    pub(super) fn content_paint_anchor(&self, arena: &NodeArena) -> Option<(f32, f32)> {
        let package = self.plain_unified_package()?;
        let [origin_x, origin_y] = self.plain_content_origin();
        // A range at the start is as if it had a box, wherever its line puts it.
        let mut shown = self.shown.pieces.iter();
        let first = shown.find(|piece| !matches!(piece, Piece::LineBreak { .. }));
        if matches!(first, Some(Piece::Text { style: Some(_), .. })) {
            return Some((origin_x, origin_y));
        }
        (package.paragraphs.iter().enumerate()).find_map(|(index, paragraph)| {
            let mut segments = package.segments_of(index);
            segments.find_map(|(at, _, child_key)| {
                let Some(child_key) = child_key else {
                    let rects = paragraph.layout.segment_rects(at);
                    let left = rects.iter().map(|rect| rect.x).reduce(f32::min)?;
                    let top = rects.iter().map(|rect| rect.y).reduce(f32::min)?;
                    let is_shown = rects.iter().any(|rect| rect.x + rect.width > left);
                    let at = (origin_x + left, origin_y + paragraph.y + top);
                    return is_shown.then_some(at);
                };
                arena.with_element_taken_ref(child_key, |el, _| {
                    let snap = el.box_model_snapshot();
                    // A projection starts at the box around its text, not at the
                    // line.
                    let segment = el.as_any().downcast_ref::<TextAreaProjectionSegment>();
                    let at = segment
                        .and_then(TextAreaProjectionSegment::content_origin)
                        .map_or((snap.x, snap.y), |[x, y]| (x, y));
                    snap.should_render.then_some(at)
                })?
            })
        })
    }
}

impl TextArea {
    pub(super) fn viewport_logical_scissor_rect(&self) -> [u32; 4] {
        let rect = Rect {
            x: self.layout_state.layout_position.x,
            y: self.layout_state.layout_position.y,
            width: self.viewport_size.width,
            height: self.viewport_size.height,
        };
        rect_to_logical_scissor_rect(rect)
    }

    /// The viewport clip in this TextArea's own layout frame, with room for
    /// glyphs that reach out of their line.
    pub(super) fn local_viewport_clip_geometry(
        &self,
    ) -> crate::view::compositor::property_tree::ClipGeometry {
        let crate::view::base_component::Size { width, height } = self.viewport_size;
        let content = self.layout_state.content_size;
        // With more content than it can show, that would show some of what is
        // scrolled out.
        let [mut above, mut below, mut beside] = self.content_overhang;
        if content.height > height {
            [above, below] = [0.0; 2];
        }
        if content.width > width {
            beside = 0.0;
        }
        crate::view::compositor::property_tree::ClipGeometry::OwnerLocal(
            crate::view::base_component::Rect {
                x: -beside,
                y: -above,
                width: beside + width + beside,
                height: above + height + below,
            },
        )
    }
}

fn rect_to_logical_scissor_rect(rect: Rect) -> [u32; 4] {
    crate::view::base_component::logical_scissor_for_clip_rect(crate::view::base_component::Rect {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    })
    .unwrap_or_default()
}

fn with_projection_text<R>(
    arena: &NodeArena,
    owner: NodeKey,
    read: impl FnOnce(&Text) -> R,
) -> Option<R> {
    arena
        .with_element_taken_ref(projection_text(arena, owner)?, |el, _| {
            el.as_any().downcast_ref::<Text>().map(read)
        })
        .flatten()
}

fn glyph_caret_in_projection(
    arena: &NodeArena,
    owner: NodeKey,
    local_char: usize,
    affinity: super::caret_map::CaretAffinity,
) -> Option<(f32, f32, f32)> {
    with_projection_text(arena, owner, |text| {
        let visible = text.content().chars().count();
        text.local_char_to_screen_position_with_affinity(
            local_char.min(visible),
            affinity == super::caret_map::CaretAffinity::Upstream,
        )
    })
    .flatten()
}

fn glyph_selection_rects_in_projection(
    arena: &NodeArena,
    owner: NodeKey,
    local_start: usize,
    local_end: usize,
) -> Option<Vec<Rect>> {
    with_projection_text(arena, owner, |text| {
        let visible = text.content().chars().count();
        text.local_selection_screen_rects(local_start.min(visible), local_end.min(visible))
    })
}

fn preedit_cursor_char_offset(preedit: &str, cursor: Option<(usize, usize)>) -> usize {
    let byte = preedit_caret_byte_offset(preedit, cursor);
    preedit[..byte].chars().count()
}

pub(super) fn preedit_caret_byte_offset(preedit: &str, cursor: Option<(usize, usize)>) -> usize {
    cursor
        .map(|(_, end)| clamp_utf8_boundary(preedit, end))
        .unwrap_or(preedit.len())
}

fn clamp_utf8_boundary(value: &str, mut byte_index: usize) -> usize {
    byte_index = byte_index.min(value.len());
    while byte_index > 0 && !value.is_char_boundary(byte_index) {
        byte_index -= 1;
    }
    byte_index
}

fn same_optional_f32_bits(left: Option<f32>, right: Option<f32>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => left.to_bits() == right.to_bits(),
        (None, None) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests;

/// The union of `ops`' rects. A single rect is its own bounds bit for bit:
/// recomputing its extent from fractional edges could round its size.
fn draw_rect_union(
    ops: &[crate::view::paint::DrawRectOp],
) -> Option<crate::view::base_component::Rect> {
    let (first, rest) = ops.split_first()?;
    let [x, y] = first.params.position;
    let [width, height] = first.params.size;
    let bounds = if rest.is_empty() {
        crate::view::base_component::Rect {
            x,
            y,
            width,
            height,
        }
    } else {
        let (mut left, mut top, mut right, mut bottom) = (x, y, x + width, y + height);
        for op in rest {
            left = left.min(op.params.position[0]);
            top = top.min(op.params.position[1]);
            right = right.max(op.params.position[0] + op.params.size[0]);
            bottom = bottom.max(op.params.position[1] + op.params.size[1]);
        }
        crate::view::base_component::Rect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    };
    ([bounds.x, bounds.y, bounds.width, bounds.height]
        .into_iter()
        .all(f32::is_finite)
        && bounds.width >= 0.0
        && bounds.height >= 0.0)
        .then_some(bounds)
}

/// The retained grammar oracles below describe recorded TextArea geometry on
/// the logical grid, where their fixtures place it.
const ORACLE_SCALE_FACTOR: f32 = 1.0;
