//! Platform abstraction traits for rfgui.
//!
//! Defines the intended boundary between the rendering/runtime core
//! (`view::viewport`) and any concrete platform backend (winit, web,
//! headless, ...).
//!
//! The core owns input and decides what a platform has to do. A host supplies
//! a [`Platform`] for each viewport. Surface handles use wgpu's portable traits.

use crate::app::{App, AppConfig, WindowTheme};
use crate::style::{Color, Cursor};
use crate::ui::{DefaultShortcut, DragPayload, Menu, Rect};
use crate::view::viewport::{SemanticAction, SemanticId, SemanticNode, SemanticTree};
use std::any::Any;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use wgpu::rwh::{HasDisplayHandle, HasWindowHandle};

pub(crate) mod assets;
mod color_profile;
mod dialog;
mod file;
mod image;
#[cfg(feature = "image-codecs")]
pub(crate) mod image_decode;
pub use assets::{AssetLoader, AssetRequest};
pub use color_profile::ColorProfile;
pub use dialog::{
    FileDialog, FileDialogKind, FileDialogReply, FileDialogRequest, FileFilter, FilePathSender,
};
pub use file::FileHandle;
pub use image::ImageData;
pub mod headless;
pub mod input;
#[cfg(any(test, feature = "renderer-test-support"))]
mod recording;
pub mod word_segmenter;

pub use headless::{HeadlessBackend, NullClipboard};
pub use input::{
    ContactId, ContactPhase, Key, Modifiers, PlatformContact, PlatformDrag, PlatformGesture,
    PlatformGestureEvent, PlatformImePreedit, PlatformIncomingDrag, PlatformInputType,
    PlatformKeyEvent, PlatformPointerButton, PlatformPointerEvent, PlatformPointerEventKind,
    PlatformPreeditAttribute, PlatformPreeditStyle, PlatformTextInput, PlatformWheelEvent,
    PointerType, WheelDeltaMode, WheelPhase,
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
/// Where there is none, `get` may return `None` and `set` drop the text. The
/// two alone make a clipboard for plain text.
pub trait Clipboard {
    fn get(&mut self) -> Option<String>;
    fn set(&mut self, text: &str);

    /// Everything on the clipboard that the engine has a [`DragPayload`] for,
    /// one of each kind. Leave out the picture when there is text as well:
    /// spreadsheets and word processors add one that hardly anybody pastes,
    /// and it takes time to decode.
    fn read(&mut self) -> Vec<DragPayload> {
        self.get().map(DragPayload::Text).into_iter().collect()
    }

    /// Replace what is on the clipboard with one thing in several forms, from
    /// which the app that pastes picks. Where only some can go together, prefer
    /// text over a picture over files.
    fn write(&mut self, items: &[DragPayload]) {
        let text = items.iter().find_map(|item| match item {
            DragPayload::Text(text) => Some(text),
            _ => None,
        });
        if let Some(text) = text {
            self.set(text);
        }
    }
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

    /// The window got the keyboard or lost it, for systems that want to know.
    fn focus_changed(&mut self, _focused: bool) {}
}

/// What assistive technology asks of a node.
#[derive(Clone, Debug)]
#[non_exhaustive]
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
    /// The user wants text and outlines to stand out more.
    pub high_contrast: bool,
    /// The color that the user chose for buttons, selections and the like.
    pub accent_color: Option<Color>,
    /// What the user reads, the preferred one first, as BCP 47 tags such as
    /// `zh-Hant-TW` or `en`. Empty if unknown.
    pub languages: Arc<[String]>,
    /// Whether [`Platform::open_window`] does anything. Not in a browser.
    pub opens_windows: bool,
    /// The system itself shows [`App::menu_bar`](crate::app::App::menu_bar), as macOS does at the top of
    /// the screen. Elsewhere it is up to a component in the window.
    pub shows_menu_bar: bool,
    /// The main one first. Empty where the system does not tell, as in a
    /// browser.
    pub screens: Arc<[Screen]>,
}

/// A screen that windows can be on. The one of this window is
/// [`ViewportHandle::screen`](crate::ui::ViewportHandle::screen).
///
/// All screens lie in one plane, in logical pixels, with the top-left corner
/// of the main one at zero. [`AppConfig::position`],
/// [`WindowCommand::SetPosition`] and [`AppEvent::Moved`] are places in it.
///
/// [`AppEvent::Moved`]: crate::app::AppEvent::Moved
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Screen {
    /// What the system calls it. Not unique, and may be empty.
    pub name: String,
    pub frame: Rect,
    /// `frame` without what the system keeps for itself, such as the menu bar
    /// and the task bar. The same as `frame` on Linux and BSD.
    pub work_area: Rect,
    /// Physical pixels per logical pixel.
    pub scale_factor: f32,
    /// What the screen makes of the pixels it gets. `None` where the system
    /// does not tell.
    pub color_profile: Option<ColorProfile>,
    /// The system takes what windows show for sRGB, as the engine draws it, and
    /// turns it into the colors of this screen. An app must not do that again.
    /// Where this is `false`, the pixels reach the screen as they are, or it is
    /// not known.
    pub color_managed: bool,
    /// It can show parts of a picture brighter than white. On Windows, only
    /// while the user has HDR turned on.
    pub hdr: bool,
    /// How bright plain white is, as a number in 16-bit output that is linear
    /// sRGB. It is 1 except on Windows with HDR, where 1 stands for 80 nits and
    /// the user chooses the brightness of everything that is not HDR.
    pub white_level: f32,
    /// How many times as bright as plain white a part of a picture can get: 1
    /// without `hdr`. On macOS, what the screen is able to at best. The brighter
    /// the user has set it, the less is left. Infinite where the system does not
    /// tell.
    pub max_brightness: f32,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            name: String::new(),
            frame: Rect::default(),
            work_area: Rect::default(),
            scale_factor: 0.,
            color_profile: None,
            color_managed: false,
            hdr: false,
            white_level: 1.,
            max_brightness: 1.,
        }
    }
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

    /// Wakes the event loop and schedules a frame. Read once, for a new
    /// viewport.
    ///
    /// The callback may run on any thread, also while the viewport is at
    /// work, so it must only schedule. The viewport does not repeat a call
    /// before the next frame: a window that is hidden or has no surface has
    /// to keep the request until it can draw. The loop wakes up even then and
    /// calls [`run_due_timers`](crate::ui::run_due_timers), which hands over
    /// what other threads sent. Hold the window weakly.
    fn waker(&self) -> Arc<dyn Fn() + Send + Sync>;

    fn clipboard(&mut self) -> &mut dyn Clipboard;

    /// Only called with a cursor that differs from the one before.
    fn set_cursor(&mut self, cursor: Cursor);

    /// Schedules a frame, as [`Self::waker`] does, on the viewport's thread.
    fn request_redraw(&mut self);

    /// Tells the system whether the app takes text right now. A system with an
    /// on-screen keyboard shows and hides that along with it.
    fn apply_ime(&mut self, command: ImeCommand);

    /// Remember [`WindowCommand::Close`] and retire the window once the call
    /// into the viewport returns.
    fn apply_window(&mut self, command: WindowCommand);

    /// Hand something to another app of the system. The viewport has checked
    /// the scheme of a URL.
    fn open(&mut self, target: OpenTarget);

    /// Remember it and open the window once the call into the viewport
    /// returns. [`AppConfig::relation`] is to the window of this platform. A
    /// host with a single window leaves [`PlatformInfo::opens_windows`] off
    /// and drops the app.
    fn open_window(&mut self, app: Box<dyn App>, config: AppConfig);

    /// A drag that an element started is leaving the window. Return `true` to
    /// carry it on, so that other apps can take it, and report what becomes of
    /// it with [`dispatch_app_drag`]. Otherwise the drag goes on in here and
    /// ends when the button is released.
    ///
    /// Some systems block until the drop. Remember the drag there, and begin
    /// once the call into the viewport returns.
    ///
    /// [`dispatch_app_drag`]: crate::view::Viewport::dispatch_app_drag
    fn start_drag(&mut self, _drag: PendingDrag) -> bool {
        false
    }

    /// Let the user choose, without waiting for them, and hand `reply` what
    /// they chose. A host that cannot answers with nothing.
    fn show_file_dialog(&mut self, _dialog: FileDialog, reply: FileDialogReply) {
        reply.send(Vec::new());
    }

    /// Show the context menu of the system. Return `true` to take it on, and
    /// report the item the user picks with [`dispatch_app_context_menu`].
    /// Otherwise the viewport draws it in the window.
    ///
    /// Most systems block until the menu closes. Remember it there, and begin
    /// once the call into the viewport returns.
    ///
    /// [`dispatch_app_context_menu`]: crate::view::Viewport::dispatch_app_context_menu
    fn show_context_menu(&mut self, _menu: &ContextMenuRequest) -> bool {
        false
    }

    /// Whether context menus open with the press of the button on this system,
    /// rather than once it is released. Read for each press.
    fn context_menu_on_press(&self) -> bool {
        false
    }

    /// Take on what [`App::menu_bar`](App::menu_bar) returned, or an empty menu without one.
    /// The viewport calls this each time the look of it changes, and needs
    /// [`PlatformInfo::shows_menu_bar`] for it.
    ///
    /// Show the keys of `keys` for a standard item, but leave it to the
    /// viewport to act on any: pass a key on first, and let the menu have it
    /// only when [`dispatch_app_key`] did not handle it. Report the item the
    /// user picks with [`dispatch_app_menu`].
    ///
    /// [`dispatch_app_key`]: crate::view::Viewport::dispatch_app_key
    /// [`dispatch_app_menu`]: crate::view::Viewport::dispatch_app_menu
    fn set_menu_bar(&mut self, _menu: &Menu, _keys: &DefaultShortcut) {}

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

/// Something that another app opens, the one the user chose for its kind.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpenTarget {
    /// A page, a mail address or whatever else has a scheme, such as
    /// `https:` or `mailto:`. One that points at a file or at code of the page
    /// is refused, as a URL may come from someone else than the user.
    Url(String),
    /// A file or folder, as if double-clicked. That also starts programs.
    /// Browsers cannot do this.
    File(PathBuf),
    /// Show the file in its folder, in Finder, Explorer or the like.
    /// Browsers cannot do this.
    Reveal(PathBuf),
}

impl OpenTarget {
    /// `false` for a URL that may do harm, see [`Self::Url`]. A viewport has
    /// checked this before its platform gets the target.
    pub fn is_allowed(&self) -> bool {
        let Self::Url(url) = self else { return true };
        let Some((scheme, _)) = url.split_once(':') else {
            return false;
        };
        // A single letter is the drive of a Windows path.
        scheme.len() > 1
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && (scheme.chars()).all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            && !["file", "javascript", "data", "blob", "vbscript"]
                .iter()
                .any(|refused| scheme.eq_ignore_ascii_case(refused))
    }
}

/// What a window is asked to do. Send it to the window of an element with
/// [`EventViewport::window_command`], or to another one through its
/// [`WindowRef`]. A page in a browser only takes the title and full screen.
///
/// [`EventViewport::window_command`]: crate::ui::EventViewport::window_command
/// [`WindowRef`]: crate::app::WindowRef
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WindowCommand {
    /// Close the host window, without asking
    /// [`App::should_close`](crate::app::App::should_close).
    Close,
    /// Do what the close button of the system does: ask first, and close the
    /// window if nothing speaks against it. A browser keeps its page.
    RequestClose,
    /// Close every window of the app, after asking each. One that stays keeps
    /// them all. A browser keeps its page.
    Quit,
    /// Quit, and start the app again with the same arguments, for example to
    /// finish an update. A window that stays calls it off, so send this again
    /// once the app has settled why. A browser keeps its page.
    Restart,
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
    /// Change the content size, in logical pixels. The top-left corner stays.
    /// Like the other places and sizes below, not in full screen.
    SetSize(u32, u32),
    /// The smallest and largest content size the user can choose. `None` lifts
    /// the limit.
    SetSizeLimits {
        min: Option<(u32, u32)>,
        max: Option<(u32, u32)>,
    },
    /// Whether the user can change the size.
    SetResizable(bool),
    /// Move the top-left corner to a place among the [`Screen`]s. Wayland does
    /// not let an app do this.
    SetPosition(i32, i32),
    /// Move to the middle of the screen the window is on. Not on Wayland.
    Center,
    /// Show the window above the others and give it the keyboard, also when it
    /// was hidden or minimized. Some systems only point the user to it while
    /// they work in another app.
    BringToFront,
    /// Hide the window without closing it, or show it again. Its app keeps
    /// running, and draws nothing meanwhile. Not on Wayland.
    SetVisible(bool),
    /// Stay above the windows of other apps. Not on Wayland.
    SetAlwaysOnTop(bool),
    /// Let the held button move the window, as on a title bar. The pointer
    /// belongs to the system from then on, so elements see it cancelled.
    StartMove,
    /// Do what a double-click on a title bar does: usually maximize or restore
    /// the window, though macOS lets the user choose.
    TitleBarDoubleClick,
}

/// A window to open, as a handler asked for it.
pub struct NewWindow {
    pub app: Box<dyn App>,
    pub config: AppConfig,
}

impl fmt::Debug for NewWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("NewWindow").field(&self.config).finish()
    }
}

/// Runs with the platform of the viewport that a handler belongs to.
pub struct PlatformCall(pub(crate) Box<dyn FnOnce(&mut dyn Any)>);

impl fmt::Debug for PlatformCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PlatformCall")
    }
}

/// IME control action.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ImeCommand {
    /// The user edits text from here on, so input methods may compose and an
    /// on-screen keyboard belongs on the screen. It may come while a finger is
    /// still down.
    Enable,
    /// Nothing takes text any more. Going from one editor to another sends this
    /// and then [`Self::Enable`], so do not close a keyboard in between.
    Disable,
    /// Tell the IME where the text caret is, in viewport-space logical
    /// pixels `(x, y, width, height)`. The platform uses this to place
    /// candidate windows.
    SetCursorRect(f32, f32, f32, f32),
}

/// A drag on its way out of the window.
#[derive(Debug, Clone)]
pub struct PendingDrag {
    pub source_id: crate::ui::NodeId,
    /// Forms of the same thing, at least one of them for other apps.
    pub payload: Vec<DragPayload>,
    /// What the app allows others to do with it.
    pub effect_allowed: crate::ui::DragEffect,
}

/// A context menu that a handler asked for.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ContextMenuRequest {
    /// Items that have nothing to do are disabled.
    pub menu: Menu,
    /// Where its corner belongs, in logical pixels of the viewport.
    pub position: (f32, f32),
}

/// What the viewport asks of its platform, until
/// [`Viewport::flush_platform`](crate::view::Viewport::flush_platform).
#[derive(Debug, Default)]
pub(crate) struct PlatformRequests {
    pub cursor: Option<Cursor>,
    pub clipboard_write: Option<Vec<DragPayload>>,
    pub request_redraw: bool,
    /// In dispatch order, as are the lists below.
    pub window_commands: Vec<WindowCommand>,
    pub ime_commands: Vec<ImeCommand>,
    pub open: Vec<OpenTarget>,
    pub windows: Vec<NewWindow>,
    pub calls: Vec<PlatformCall>,
    pub file_dialogs: Vec<FileDialogRequest>,
    pub context_menu: Option<ContextMenuRequest>,
    pub pending_drag: Option<PendingDrag>,
    /// Read the clipboard and dispatch a [`crate::ui::PasteEvent`].
    pub request_paste: bool,
}
