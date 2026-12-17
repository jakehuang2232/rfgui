//! Browser adapters for a canvas host.
mod canvas;
mod resources;

pub use canvas::WebCanvasSurfaceTarget;
pub use resources::{browser_asset_loader, load_browser_fonts, load_web_font_from_url};
use rfgui::platform::CursorSink;
use rfgui::style::Cursor;
use web_sys::HtmlCanvasElement;

/// Return the CSS `cursor` property value for a given `Cursor`. Keeps the
/// mapping in one place so backends, docs, and tests agree.
pub fn cursor_to_css_name(cursor: Cursor) -> &'static str {
    match cursor {
        Cursor::Default => "default",
        Cursor::ContextMenu => "context-menu",
        Cursor::Help => "help",
        Cursor::Pointer => "pointer",
        Cursor::Progress => "progress",
        Cursor::Wait => "wait",
        Cursor::Cell => "cell",
        Cursor::Crosshair => "crosshair",
        Cursor::Text => "text",
        Cursor::VerticalText => "vertical-text",
        Cursor::Alias => "alias",
        Cursor::Copy => "copy",
        Cursor::Move => "move",
        Cursor::NoDrop => "no-drop",
        Cursor::NotAllowed => "not-allowed",
        Cursor::Grab => "grab",
        Cursor::Grabbing => "grabbing",
        Cursor::EResize => "e-resize",
        Cursor::NResize => "n-resize",
        Cursor::NeResize => "ne-resize",
        Cursor::NwResize => "nw-resize",
        Cursor::SResize => "s-resize",
        Cursor::SeResize => "se-resize",
        Cursor::SwResize => "sw-resize",
        Cursor::WResize => "w-resize",
        Cursor::EwResize => "ew-resize",
        Cursor::NsResize => "ns-resize",
        Cursor::NeswResize => "nesw-resize",
        Cursor::NwseResize => "nwse-resize",
        Cursor::ColResize => "col-resize",
        Cursor::RowResize => "row-resize",
        Cursor::AllScroll => "all-scroll",
        Cursor::ZoomIn => "zoom-in",
        Cursor::ZoomOut => "zoom-out",
        Cursor::DndAsk => "alias",
        Cursor::AllResize => "move",
    }
}

/// CursorSink that writes the cursor as a CSS property on a canvas element.
#[derive(Default)]
pub struct CanvasCursorSink {
    canvas: Option<HtmlCanvasElement>,
}

impl CanvasCursorSink {
    pub fn new(canvas: HtmlCanvasElement) -> Self {
        Self {
            canvas: Some(canvas),
        }
    }
}

impl CursorSink for CanvasCursorSink {
    fn set_cursor(&mut self, cursor: Cursor) {
        if let Some(canvas) = &self.canvas {
            let _ = canvas
                .style()
                .set_property("cursor", cursor_to_css_name(cursor));
        }
    }
}
