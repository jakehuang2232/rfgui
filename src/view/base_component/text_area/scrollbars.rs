//! The scrollbars of a `TextArea`, drawn over its text.

use crate::style::ScrollbarTheme;
use crate::view::base_component::element::{ScrollPort, Scrollbars};
use crate::view::base_component::{LAYOUT_FIT_TOLERANCE, Position, Rect};
use crate::view::paint::DrawRectOp;

use super::TextArea;

impl TextArea {
    /// Whether scrolling goes over the lines. Without `multiline` there may
    /// still be several, when they wrap, but a single one that is taller than
    /// its field is no text to scroll to.
    pub(super) fn scrolls_over_lines(&self) -> bool {
        let line = self.font_size.max(1.0) * self.line_height;
        self.multiline || (self.auto_wrap && self.layout_state.content_size.height > line * 1.5)
    }

    /// The view of the text, with the top left corner of the text area at a
    /// point. As on macOS, a field of a single line has no scrollbar. Text
    /// that wraps has none along its lines: only the space a line hangs over
    /// its end with is there.
    pub(super) fn scroll_port(&self, [x, y]: [f32; 2]) -> ScrollPort {
        let max = self.max_scroll();
        let shown = |max: f32, has: bool| {
            if has && max > LAYOUT_FIT_TOLERANCE {
                max
            } else {
                0.0
            }
        };
        ScrollPort {
            view: Rect {
                x,
                y,
                width: self.viewport_size.width,
                height: self.viewport_size.height,
            },
            content: self.layout_state.content_size,
            offset: Position {
                x: self.scroll_x,
                y: self.scroll_y,
            },
            max: (
                shown(max.0, self.multiline && !self.auto_wrap),
                shown(max.1, self.scrolls_over_lines()),
            ),
            device_scale: self.device_scale,
        }
    }

    /// Whether the scrollbars are drawn light, for a dark interface.
    pub(super) fn has_light_scrollbar(&self) -> bool {
        match self.scrollbar_theme {
            ScrollbarTheme::Light => false,
            ScrollbarTheme::Dark => true,
            ScrollbarTheme::Auto => crate::view::renderer_adapter::is_light(self.color),
        }
    }

    pub(super) fn is_on_scrollbar(&self, local_x: f32, local_y: f32) -> bool {
        self.scrollbars
            .at(&self.scroll_port([0.0; 2]), local_x, local_y)
            .is_some()
    }

    /// Changes the scrollbars given what they are drawn for.
    pub(super) fn with_scrollbars<R>(
        &mut self,
        change: impl FnOnce(&mut Scrollbars, &ScrollPort) -> R,
    ) -> R {
        let port = self.scroll_port([0.0; 2]);
        change(&mut self.scrollbars, &port)
    }

    /// What the scrollbars paint, and the view they lie in.
    pub(super) fn scrollbar_payload(
        &self,
        paint_offset: [f32; 2],
    ) -> Option<(Rect, Vec<DrawRectOp>)> {
        let position = self.layout_state.layout_position;
        let port = self.scroll_port([position.x + paint_offset[0], position.y + paint_offset[1]]);
        let overlay = self.scrollbars.overlay(&port, self.has_light_scrollbar());
        let ops = crate::view::paint::scrollbar_rects(overlay);
        (!ops.is_empty()).then_some((port.view, ops))
    }
}
