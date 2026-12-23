//! Text paint recording: the prepared glyph payload built from the shaped
//! context measure produced. Text draws no selection.

use crate::style::ColorLike;
use crate::view::inline_text_pass_adapter::inline_ifc_paint_input_to_text_pass_staging_input;
use crate::view::render_pass::text_pass::{TextPassPreparedFragment, TextPassPreparedParams};

use super::Text;
use super::paint_cache::{TextPaintKey, TextPaintMemo};
use std::sync::Arc;

impl Text {
    /// Whether there is anything to record. Opacity has no say: it belongs to
    /// the effect group.
    pub(super) fn is_paint_visible(&self) -> bool {
        self.layout_state.should_render && !self.backface_culled && !self.content.is_empty()
    }

    pub(super) fn standalone_paint_bounds(&self) -> super::super::Rect {
        super::super::Rect {
            x: self.layout_state.layout_position.x,
            y: self.layout_state.layout_position.y,
            width: self.size.width.max(self.layout_state.layout_size.width),
            height: self.size.height.max(self.layout_state.layout_size.height),
        }
    }

    /// The immutable source recording reads: owned by an inline formatting
    /// context, or shaped by this Text itself. `None` without one.
    ///
    /// Either way the glyphs are shaped without their color.
    fn shadow_text_paint_source(&self) -> Option<ShadowTextPaintSource<'_>> {
        let color = self.drawn_color().to_rgba_f32();
        if let Some(input) = self.inline_ifc_owned_paint_input() {
            let installed = self.inline_ifc_owned_paint_bounds()?;
            let bounds = super::super::Rect {
                x: installed.x,
                y: installed.y,
                width: installed.width,
                height: installed.height,
            };
            return Some(ShadowTextPaintSource {
                bounds,
                input: self.is_paint_visible().then_some(input),
                color,
            });
        }
        let bounds = self.standalone_paint_bounds();
        if !self.is_paint_visible() {
            return Some(ShadowTextPaintSource {
                bounds,
                input: None,
                color,
            });
        }
        let input = self.shaped_context.as_ref()?.text_pass_paint_input_ref();
        Some(ShadowTextPaintSource {
            bounds,
            input: Some(input),
            color,
        })
    }

    /// Recording materializes the glyph vector on a cache miss.
    pub(super) fn prepared_shadow_text_payload(
        &self,
        paint_offset: [f32; 2],
    ) -> Option<Arc<PreparedShadowTextPayload>> {
        let source = self.shadow_text_paint_source()?;
        let Some(input) = source.input.filter(|input| !input.glyphs.is_empty()) else {
            return Some(Arc::new(PreparedShadowTextPayload {
                bounds: source.bounds,
                op: None,
            }));
        };
        let key = TextPaintKey::new(self, &source, paint_offset);
        let fragments = vec![source.fragment(paint_offset)];
        let memo = self.paint_memo.borrow();
        let same_glyphs = memo.as_ref().filter(|memo| memo.key.has_glyphs_of(&key));
        if let Some(memo) = same_glyphs.filter(|memo| memo.key.matches(&key)) {
            return Some(memo.payload.clone());
        }
        let op = match same_glyphs.and_then(|memo| memo.payload.op.as_ref()) {
            Some(op) => op.with_fragments(fragments),
            None => crate::view::paint::PreparedTextOp::new(TextPassPreparedParams {
                staging_input: inline_ifc_paint_input_to_text_pass_staging_input(
                    input, 1.0, 0, 1.0,
                )
                .into(),
                fragments,
                scissor_rect: None,
                stencil_clip_id: None,
            }),
        }?;
        drop(memo);
        let payload = Arc::new(PreparedShadowTextPayload {
            bounds: source.bounds,
            op: Some(op),
        });
        *self.paint_memo.borrow_mut() = Some(Box::new(TextPaintMemo {
            key,
            payload: payload.clone(),
        }));
        Some(payload)
    }

    /// What recording this Text draws.
    #[cfg(test)]
    pub(crate) fn recorded_op_for_test(&self) -> Option<crate::view::paint::PreparedTextOp> {
        self.prepared_shadow_text_payload([0.0; 2])?.op.clone()
    }

    #[cfg(test)]
    pub(crate) fn shaped_context_for_test(
        &self,
    ) -> Option<&std::sync::Arc<crate::view::inline_formatting_context::InlineFormattingContext>>
    {
        self.shaped_context.as_ref()
    }
}

pub(super) struct PreparedShadowTextPayload {
    pub(super) bounds: super::super::Rect,
    pub(super) op: Option<crate::view::paint::PreparedTextOp>,
}

pub(super) struct ShadowTextPaintSource<'a> {
    pub(super) bounds: super::super::Rect,
    input: Option<&'a crate::view::inline_formatting_context::InlineIfcTextPassPaintInput>,
    pub(super) color: [f32; 4],
}

impl ShadowTextPaintSource<'_> {
    fn fragment(&self, paint_offset: [f32; 2]) -> TextPassPreparedFragment {
        TextPassPreparedFragment {
            origin: [
                self.bounds.x + paint_offset[0],
                self.bounds.y + paint_offset[1],
            ],
            size: [self.bounds.width, self.bounds.height],
            color: self.color,
        }
    }
}
