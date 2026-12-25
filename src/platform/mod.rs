//! Platform abstraction traits for rfgui.
//!
//! Defines the intended boundary between the rendering/runtime core
//! (`view::viewport`) and any concrete platform backend (winit, web,
//! headless, ...).
//!
//! The core owns input and decides what a platform has to do. A host supplies
//! a [`Platform`] for each viewport. Surface handles use wgpu's portable traits.

use crate::app::WindowTheme;
use crate::style::Cursor;
use crate::ui::DefaultShortcut;
use crate::view::viewport::{SemanticAction, SemanticId, SemanticNode, SemanticTree};
use std::any::Any;
use std::sync::Arc;
use wgpu::rwh::{HasDisplayHandle, HasWindowHandle};

pub(crate) mod assets;
pub use assets::{AssetLoader, AssetRequest};
pub mod headless;
pub mod input;
#[cfg(any(test, feature = "renderer-test-support"))]
mod recording;
pub mod word_segmenter;

pub use headless::{HeadlessBackend, NullClipboard};
pub use input::{
    ContactId, ContactPhase, Key, Modifiers, PlatformContact, PlatformImePreedit,
    PlatformInputType, PlatformKeyEvent, PlatformPointerButton, PlatformPointerEvent,
    PlatformPointerEventKind, PlatformPreeditAttribute, PlatformPreeditStyle, PlatformTextInput,
    PlatformWheelEvent, PointerType, WheelDeltaMode, WheelPhase,
};
#[cfg(any(test, feature = "renderer-test-support"))]
pub use recording::RecordingPlatform;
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
/// Where there is none, `get` may return `None` and `set` drop the text.
pub trait Clipboard {
    fn get(&mut self) -> Option<String>;
    fn set(&mut self, text: &str);
}

/// Connects one window to a screen reader or another assistive technology.
///
/// The viewport asks for the requests before each frame and hands over the
/// tree after it. Nothing here runs without a frame, so schedule one when the
/// system asks for something or starts to listen.
pub trait Accessibility {
    /// What the system asked for since the last call, in order.
    ///
    /// A system that calls from another thread has to leave its requests in a
    /// queue. Name targets from the tree the system last got: the viewport
    /// ignores those that are gone or changed too much.
    fn take_requests(&mut self) -> Vec<AccessibilityRequest>;

    /// Whether the system listens. The viewport builds no tree otherwise.
    fn is_active(&self) -> bool;

    /// The whole tree after a frame. Keep it to pass on only what
    /// [`SemanticTree::changes_since`] finds, and to answer the system between
    /// frames.
    fn update(&mut self, tree: SemanticTree);
}

/// What assistive technology asks of a node.
#[derive(Clone, Debug)]
pub enum AccessibilityRequest {
    Action {
        target: SemanticId,
        action: SemanticAction,
    },
    /// Select text in an editor.
    /// See [`Viewport::set_semantic_selection`](crate::view::Viewport::set_semantic_selection).
    Select {
        /// The editor as it was when the offsets were taken.
        editor: SemanticNode,
        anchor: usize,
        focus: usize,
    },
}

/// Settings of the system that apps follow. A platform starts from the default,
/// which also stands for what the system does not tell:
///
/// ```
/// use rfgui::{app::WindowTheme, platform::PlatformInfo};
///
/// let mut info = PlatformInfo::default();
/// info.theme = WindowTheme::Dark;
/// ```
///
/// The state of the window is not in here. The host reports that in order with
/// the input, through
/// [`Viewport::dispatch_app_event`](crate::view::Viewport::dispatch_app_event).
#[derive(Debug, Default, Clone, PartialEq)]
#[non_exhaustive]
pub struct PlatformInfo {
    pub theme: WindowTheme,
    /// The user wants less motion on the screen. The engine leaves it to the
    /// app which animations to drop.
    pub reduce_motion: bool,
}

/// What a host does for one viewport. The host hands it over with
/// [`Viewport::with_platform`](crate::view::Viewport::with_platform), and the
/// viewport calls it once the event or frame that asked is over.
///
/// A method must not call into the viewport. When a system call reports back
/// at once, such as a window that resizes while it is told to, queue that
/// event and deliver it after the call into the viewport returns.
///
/// Features only one system has belong on the type itself. Apps reach them
/// through [`ViewportControl::platform_mut`](crate::view::ViewportControl::platform_mut).
pub trait Platform: Any {
    /// The settings of this system as they are now. The viewport asks when it
    /// is created and before each frame, so keep them at hand, and schedule a
    /// frame when one changes. There is no need to report it otherwise.
    fn info(&self) -> PlatformInfo;

    /// Keys the user of this system expects. Read once, for a new viewport.
    fn default_shortcut(&self) -> DefaultShortcut {
        DefaultShortcut::standard()
    }

    /// Where images and SVG come from. Read once, for a new viewport.
    fn asset_loader(&self) -> AssetLoader {
        AssetLoader::default()
    }

    /// Schedules a frame. Read once, for a new viewport.
    ///
    /// The callback may run on any thread, also while the viewport is at
    /// work, so it must only schedule. The viewport does not repeat a call
    /// before the next frame: a window that is hidden or has no surface has
    /// to keep the request until it can draw. Hold the window weakly.
    fn waker(&self) -> Arc<dyn Fn() + Send + Sync>;

    fn clipboard(&mut self) -> &mut dyn Clipboard;

    /// Only called with a cursor that differs from the one before.
    fn set_cursor(&mut self, cursor: Cursor);

    /// Schedules a frame, as [`Self::waker`] does, on the viewport's thread.
    fn request_redraw(&mut self);

    fn apply_ime(&mut self, command: ImeCommand);

    /// Remember [`WindowCommand::Close`] and retire the window once the call
    /// into the viewport returns.
    fn apply_window(&mut self, command: WindowCommand);

    fn start_drag(&mut self, _drag: PendingDrag) {}

    /// The way to this system's assistive technology, if it has one.
    fn accessibility(&mut self) -> Option<&mut dyn Accessibility> {
        None
    }

    /// Whether the system itself reports copy, cut and paste, as a browser
    /// does. The viewport then leaves those keys to it.
    fn sends_clipboard_events(&self) -> bool {
        false
    }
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

/// What the viewport asks of its platform, until
/// [`Viewport::flush_platform`](crate::view::Viewport::flush_platform).
#[derive(Debug, Default)]
pub(crate) struct PlatformRequests {
    pub cursor: Option<Cursor>,
    pub clipboard_write: Option<String>,
    pub request_redraw: bool,
    /// In dispatch order, as are the two below.
    pub window_commands: Vec<WindowCommand>,
    pub ime_commands: Vec<ImeCommand>,
    pub pending_drags: Vec<PendingDrag>,
    /// Read the clipboard and dispatch a [`crate::ui::PasteEvent`].
    pub request_paste: bool,
}
