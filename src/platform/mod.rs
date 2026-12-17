//! Platform abstraction traits for rfgui.
//!
//! Defines the intended boundary between the rendering/runtime core
//! (`view::viewport`) and any concrete platform backend (winit, web,
//! headless, ...).
//!
//! The core owns input, platform requests and the service contracts. Hosts
//! supply OS or browser adapters. Surface handles use wgpu's portable traits.

use crate::style::Cursor;
use wgpu::rwh::{HasDisplayHandle, HasWindowHandle};

pub(crate) mod assets;
pub use assets::{AssetLoader, AssetRequest};
pub mod callback;
pub mod headless;
pub mod input;
pub mod word_segmenter;

pub use callback::{CallbackCursorSink, CallbackRedrawRequester};
pub use headless::{HeadlessBackend, NullClipboard, NullCursorSink, NullRedrawRequester};
pub use input::{
    ContactId, ContactPhase, Key, Modifiers, PlatformContact, PlatformImePreedit,
    PlatformInputType, PlatformKeyEvent, PlatformPointerButton, PlatformPointerEvent,
    PlatformPointerEventKind, PlatformPreeditAttribute, PlatformPreeditStyle, PlatformTextInput,
    PlatformWheelEvent, PointerType, WheelDeltaMode, WheelPhase,
};
pub use word_segmenter::{
    GraphemeSegmenter, LineSegmenter, TextSegmenter, WordSegmenter, next_word_boundary,
    prev_word_boundary, word_segmenter,
};

/// A portable pair of window and display handles.
pub trait WindowHandle: HasWindowHandle + HasDisplayHandle {}
impl<T: HasWindowHandle + HasDisplayHandle + ?Sized> WindowHandle for T {}

/// Anything that can back a `wgpu::Surface`.
///
/// Hosts own the native window or canvas and keep it alive while attached.
pub trait SurfaceTarget: WindowHandle + Send + Sync {}

impl<T> SurfaceTarget for T where T: WindowHandle + Send + Sync + ?Sized {}

/// Read/write access to the host clipboard.
///
/// Backend-provided. On platforms without a clipboard (headless tests, some
/// wasm contexts) implementors may return `None` from `get` and silently drop
/// writes in `set`.
pub trait Clipboard {
    fn get(&mut self) -> Option<String>;
    fn set(&mut self, text: &str);
}

/// Sink for mouse-cursor changes produced by the viewport.
///
/// The viewport records the desired cursor per frame; the backend is expected
/// to apply it to the native window. Idempotent — the backend is responsible
/// for deduping redundant updates if it cares.
pub trait CursorSink {
    fn set_cursor(&mut self, cursor: Cursor);
}

/// Request that the host schedule another redraw.
///
/// The viewport can mark itself dirty internally; this trait exists so a
/// backend can also be poked externally (e.g. by an animation plugin inside
/// the viewport asking the event loop to wake up on the next vsync).
pub trait RedrawRequester {
    fn request_redraw(&self);
}

/// Bundle of platform capabilities passed into user-facing `App` hooks.
///
/// The viewport itself never stores one of these; it is assembled by the
/// backend once per event/frame and handed down through `AppContext`.
pub struct PlatformServices<'a> {
    pub clipboard: &'a mut dyn Clipboard,
    pub cursor: &'a mut dyn CursorSink,
    pub redraw: &'a dyn RedrawRequester,
}

/// Host window lifecycle action requested by a handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowCommand {
    /// Close the host window.
    Close,
    /// Minimize the host window.
    Minimize,
    /// Maximize the host window.
    Maximize,
    /// Undo minimize / maximize.
    Restore,
    /// Enter (true) or exit (false) fullscreen.
    SetFullscreen(bool),
    /// Replace the host window title.
    SetTitle(String),
}

/// IME control action.
#[derive(Debug, Clone, PartialEq)]
pub enum ImeCommand {
    /// Enable IME composition.
    Enable,
    /// Disable IME composition.
    Disable,
    /// Tell the IME where the text caret is, in viewport-space logical
    /// pixels `(x, y, width, height)`. The platform uses this to place
    /// candidate windows.
    SetCursorRect(f32, f32, f32, f32),
}

/// Outbound drag-initiation request. Runner drives the OS drag
/// machinery and delivers [`crate::ui::DragEndEvent`] back when the
/// operation completes.
#[derive(Debug, Clone)]
pub struct PendingDrag {
    pub source_id: crate::ui::NodeId,
    pub payload: Vec<crate::ui::DragPayload>,
    pub effect_allowed: crate::ui::DragEffect,
}

/// Outbound requests drained from the viewport after a frame or event
/// dispatch. The backend applies these to real platform APIs.
///
#[derive(Debug, Default, Clone)]
pub struct PlatformRequests {
    /// Most-recently-requested cursor, if the viewport wants to change it.
    pub cursor: Option<Cursor>,
    /// Text the viewport wants written to the host clipboard.
    pub clipboard_write: Option<String>,
    /// Whether the viewport wants another redraw scheduled.
    pub request_redraw: bool,
    /// Host window lifecycle ops batched in dispatch order. Drained once
    /// per frame; the backend applies them sequentially.
    pub window_commands: Vec<WindowCommand>,
    /// IME control ops batched in dispatch order.
    pub ime_commands: Vec<ImeCommand>,
    /// Drag operations the viewport wants the runner to start. Usually
    /// zero or one per frame.
    pub pending_drags: Vec<PendingDrag>,
    /// Runner should read the OS clipboard and dispatch a
    /// [`crate::ui::PasteEvent`]. Coalesced to a single request per
    /// frame — duplicates are idempotent.
    pub request_paste: bool,
}

impl PlatformRequests {
    /// Consume the portable requests exactly once. Write before reading a
    /// requested paste. Return nonempty text for the host to dispatch after
    /// releasing its services. Window, IME and drag commands stay with the host.
    pub fn apply_services(&mut self, services: PlatformServices<'_>) -> Option<String> {
        if let Some(cursor) = self.cursor.take() {
            services.cursor.set_cursor(cursor);
        }
        if let Some(text) = self.clipboard_write.take() {
            services.clipboard.set(&text);
        }
        if std::mem::take(&mut self.request_redraw) {
            services.redraw.request_redraw();
        }
        if std::mem::take(&mut self.request_paste) {
            services.clipboard.get().filter(|text| !text.is_empty())
        } else {
            None
        }
    }

    pub fn is_empty(&self) -> bool {
        self.cursor.is_none()
            && self.clipboard_write.is_none()
            && !self.request_redraw
            && self.window_commands.is_empty()
            && self.ime_commands.is_empty()
            && self.pending_drags.is_empty()
            && !self.request_paste
    }
}

#[cfg(test)]
mod tests;
