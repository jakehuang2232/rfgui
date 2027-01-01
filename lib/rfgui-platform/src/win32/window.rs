//! One native window and what Windows tells it.
use super::app;
use super::appearance::{self, Icons};
use super::config::WindowConfigWindows;
use super::cursor;
use super::drop::DropTarget;
use super::ime::Ime;
use super::keyboard::Keyboard;
use super::pointer::Pointer;
use super::screen_request;
use super::screens::{self, BASE_DPI, area};
use super::settings;
use super::visuals::Visuals;
use crate::edges::{self, Edge};
use crate::screen_plane::Plane;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle,
};
use rfgui::app::{AppEvent, WindowMode, WindowTheme};
use rfgui::host::{WindowHost, WindowInput, guard, uses_direct_composition};
use rfgui::platform::{PlatformInfo, Screen, WindowCommand};
use rfgui::style::Cursor;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::num::NonZeroIsize;
use std::rc::{Rc, Weak};
use std::sync::OnceLock;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{HDC, InvalidateRect, PtInRect, SC_SCREENSAVE, ScreenToClient};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, PCWSTR, Result, w};

/// What decides the native style.
#[derive(Clone, Copy)]
struct Look {
    decorations: bool,
    resizable: bool,
    /// It belongs to another window, and is minimized with that.
    is_owned: bool,
    above: bool,
    fullscreen: bool,
    /// Windows keeps no picture of its own for the window. What it draws into
    /// that, such as a title bar, would show through.
    composed: bool,
}

impl Look {
    fn style(self) -> WINDOW_STYLE {
        // Without a caption Windows neither snaps nor animates the window. If
        // the app wants none, `WM_NCCALCSIZE` hides it.
        let mut style = WS_CLIPSIBLINGS | WS_CLIPCHILDREN | WS_SYSMENU;
        if !self.fullscreen {
            style |= WS_CAPTION;
            if self.resizable {
                style |= WS_SIZEBOX | WS_MAXIMIZEBOX;
            }
        }
        if self.is_owned {
            style |= WS_POPUP;
        } else {
            style |= WS_MINIMIZEBOX;
        }
        style
    }

    fn extended(self) -> WINDOW_EX_STYLE {
        let mut style = WS_EX_WINDOWEDGE;
        if !self.is_owned {
            style |= WS_EX_APPWINDOW;
        }
        if self.above {
            style |= WS_EX_TOPMOST;
        }
        if self.composed {
            style |= WS_EX_NOREDIRECTIONBITMAP;
        }
        style
    }
}

#[derive(Clone, Copy, Default)]
struct Limits {
    min: Option<(u32, u32)>,
    max: Option<(u32, u32)>,
}

pub(super) struct NativeWindow {
    window: HWND,
    host: Rc<WindowHost>,
    look: Cell<Look>,
    /// Without decorations, Windows still draws a shadow.
    shadow: bool,
    limits: Cell<Limits>,
    /// Content size in physical pixels.
    size: Cell<(u32, u32)>,
    /// The same in logical ones, which stays when the scale changes.
    logical_size: Cell<(f64, f64)>,
    scale: Cell<f64>,
    rescaling: Cell<bool>,
    position: Cell<Option<(i32, i32)>>,
    screen: RefCell<Option<Screen>>,
    mode: Cell<WindowMode>,
    /// For when the window is shown.
    next_mode: Cell<WindowMode>,
    /// Where it was before it filled the screen.
    before_fullscreen: Cell<Option<WINDOWPLACEMENT>>,
    hidden: Cell<bool>,
    /// The app was told that nobody sees the window.
    unseen: Cell<bool>,
    /// A dialog is open for this window and takes its input.
    blocked: Cell<bool>,
    /// The native window is gone.
    closed: Cell<bool>,
    info: RefCell<PlatformInfo>,
    plane: RefCell<Plane>,
    cursor: Cell<HCURSOR>,
    skip_taskbar: bool,
    /// Until the first frame. A transparent window has nothing to show.
    background: Option<COLORREF>,
    icons: OnceCell<Icons>,
    drops: RefCell<Option<DropTarget>>,
    pub(super) pointer: Pointer,
    pub(super) keyboard: Keyboard,
    pub(super) ime: Ime,
}

thread_local! {
    /// By their handles, while the native windows are there.
    static WINDOWS: RefCell<HashMap<isize, Weak<NativeWindow>>> = RefCell::default();
}

fn class() -> Result<(PCWSTR, HINSTANCE)> {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    let name = w!("rfgui window");
    // SAFETY: the procedure takes any message.
    let instance = unsafe { GetModuleHandleW(None) }?.into();
    REGISTERED.get_or_init(|| {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            // All of the content depends on the size.
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(receive),
            hInstance: instance,
            lpszClassName: name,
            ..Default::default()
        };
        // SAFETY: Windows copies the class and the name.
        unsafe { RegisterClassExW(&class) != 0 }
    });
    Ok((name, instance))
}

unsafe extern "system" fn receive(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let known = NativeWindow::find(window);
    let answer = known.and_then(|known| guard(|| known.receive(message, wparam, lparam)).flatten());
    // SAFETY: these are the arguments of the call.
    answer.unwrap_or_else(|| unsafe { DefWindowProcW(window, message, wparam, lparam) })
}

/// Two numbers in one, as Windows packs places and sizes.
pub(super) fn low_word(value: usize) -> u16 {
    value as u16
}

pub(super) fn high_word(value: usize) -> u16 {
    (value >> 16) as u16
}

pub(super) fn point(lparam: LPARAM) -> POINT {
    POINT {
        x: i32::from(low_word(lparam.0 as usize) as i16),
        y: i32::from(high_word(lparam.0 as usize) as i16),
    }
}

fn to_physical((width, height): (f64, f64), scale: f64) -> (u32, u32) {
    let length = |length: f64| (length * scale).round().max(1.) as u32;
    (length(width), length(height))
}

fn wide((width, height): (u32, u32)) -> (f64, f64) {
    (width.into(), height.into())
}

/// Where Windows starts to count on the screen of this rectangle when it keeps
/// a placement. The task bar may be at the top or on the left.
fn workspace(rect: &RECT) -> (i32, i32) {
    screens::of_rect(rect).map_or((0, 0), |(screen, work)| {
        (work.left - screen.left, work.top - screen.top)
    })
}

impl NativeWindow {
    /// The window stays hidden until `show`, for everything to be connected.
    pub(super) fn new(
        config: &WindowConfigWindows,
        opener: Option<&Rc<WindowHost>>,
    ) -> Result<Rc<Self>> {
        let app = &config.app;
        let host = WindowHost::new(app.relation, opener);
        let owner = host.owner().and_then(|owner| Self::of_host(&owner));
        let look = Look {
            decorations: app.decorations,
            resizable: app.resizable,
            is_owned: owner.is_some(),
            above: app.always_on_top,
            fullscreen: false,
            composed: uses_direct_composition(app.transparent),
        };
        let (plane, screens) = screens::read();
        // Windows knows a good place for what nobody has an opinion on.
        let corner = (app.position)
            .map(|position| plane.to_physical(position))
            .or_else(|| {
                let frame = area(owner.as_ref()?.resting_frame());
                Some((frame.x, frame.y))
            });
        let (x, y) = corner.unwrap_or((CW_USEDEFAULT, CW_USEDEFAULT));
        let (class, instance) = class()?;
        // SAFETY: the class is registered, and the title ends with a zero.
        let window = unsafe {
            CreateWindowExW(
                look.extended(),
                class,
                &HSTRING::from(&app.title),
                look.style(),
                x,
                y,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                owner.as_ref().map(|owner| owner.window),
                None,
                Some(instance),
                None,
            )
        }?;
        let mut info = settings::read();
        info.screens = screens.into();
        let this = Rc::new(Self {
            window,
            host,
            look: Cell::new(look),
            shadow: config.shadow,
            limits: Cell::new(Limits {
                min: app.min_size,
                max: app.max_size,
            }),
            size: Cell::new((0, 0)),
            logical_size: Cell::new((0., 0.)),
            // SAFETY: the window is there.
            scale: Cell::new(f64::from(unsafe { GetDpiForWindow(window) }) / BASE_DPI),
            rescaling: Cell::new(false),
            position: Cell::new(None),
            screen: RefCell::default(),
            mode: Cell::new(WindowMode::Normal),
            next_mode: Cell::new(app.mode),
            before_fullscreen: Cell::new(None),
            hidden: Cell::new(true),
            unseen: Cell::new(false),
            blocked: Cell::new(false),
            closed: Cell::new(false),
            info: RefCell::new(info),
            plane: RefCell::new(plane),
            cursor: Cell::new(cursor::native(Cursor::Default)),
            skip_taskbar: config.skip_taskbar,
            background: (!app.transparent).then(|| appearance::background(app)),
            icons: OnceCell::new(),
            drops: RefCell::default(),
            pointer: Pointer::default(),
            keyboard: Keyboard::default(),
            ime: Ime::default(),
        });
        WINDOWS.with_borrow_mut(|windows| {
            windows.insert(window.0 as isize, Rc::downgrade(&this));
        });
        this.set_up_ime();
        appearance::apply(window, config);
        appearance::set_dark(window, this.is_dark());
        let _ = this.icons.set(Icons::new(window, config));
        // Only now does it know how to draw its frame.
        this.update_style();
        this.set_content_size(wide(app.initial_size));
        if let Some(owner) = owner.filter(|_| app.position.is_none()) {
            let frame = area(this.frame());
            this.move_to(area(owner.resting_frame()).centered((frame.width, frame.height)));
        }
        this.read_size();
        this.report_screen();
        *this.drops.borrow_mut() = DropTarget::new(window);
        Ok(this)
    }

    pub(super) fn find(window: HWND) -> Option<Rc<Self>> {
        WINDOWS
            .try_with(|windows| windows.borrow().get(&(window.0 as isize))?.upgrade())
            .ok()?
    }

    fn of_host(host: &Rc<WindowHost>) -> Option<Rc<Self>> {
        WINDOWS.with_borrow(|windows| {
            (windows.values().filter_map(Weak::upgrade))
                .find(|window| Rc::ptr_eq(&window.host, host))
        })
    }

    pub(super) fn host(&self) -> &Rc<WindowHost> {
        &self.host
    }

    pub(super) fn native(&self) -> HWND {
        self.window
    }

    pub(super) fn push(&self, input: impl Into<WindowInput>) {
        self.host.push(input);
    }

    pub(super) fn scale(&self) -> f64 {
        self.scale.get()
    }

    /// Content size in physical pixels.
    pub(super) fn physical_size(&self) -> (u32, u32) {
        self.size.get()
    }

    /// A position in the content, from physical pixels.
    pub(super) fn logical(&self, at: POINT) -> (f32, f32) {
        let scale = self.scale();
        let length = |length: i32| (f64::from(length) / scale) as f32;
        (length(at.x), length(at.y))
    }

    /// A position in the content, from one on the screens.
    pub(super) fn to_content(&self, mut at: POINT) -> POINT {
        // SAFETY: the point is valid for the call. If the window is gone, the
        // point stays as it is.
        let _ = unsafe { ScreenToClient(self.window, &mut at) };
        at
    }

    pub(super) fn is_in_content(&self, at: POINT) -> bool {
        let (width, height) = self.size.get();
        let content = RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        // SAFETY: the rectangle is valid for the call.
        unsafe { PtInRect(&content, at) }.as_bool()
    }

    fn frame(&self) -> RECT {
        let mut frame = RECT::default();
        // SAFETY: the rectangle is valid for the call. If the window is gone,
        // it stays empty.
        let _ = unsafe { GetWindowRect(self.window, &mut frame) };
        frame
    }

    fn placement(&self) -> WINDOWPLACEMENT {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        // SAFETY: the structure tells its size. If the window is gone, the rest
        // stays empty.
        let _ = unsafe { GetWindowPlacement(self.window, &mut placement) };
        placement
    }

    fn set_placement(&self, placement: &WINDOWPLACEMENT) {
        // SAFETY: the structure tells its size.
        let _ = unsafe { SetWindowPlacement(self.window, placement) };
    }

    /// Where the window is, or comes back to if it is minimized.
    fn resting_frame(&self) -> RECT {
        if !self.is_minimized() {
            return self.frame();
        }
        let mut frame = self.placement().rcNormalPosition;
        let (x, y) = workspace(&frame);
        frame.left += x;
        frame.right += x;
        frame.top += y;
        frame.bottom += y;
        frame
    }

    /// The window has a size for later, and another one or none at the moment.
    fn is_put_away(&self) -> bool {
        self.is_minimized() || (self.hidden.get() && self.is_maximized())
    }

    /// Change where the window comes back to, and leave it as it is until then.
    fn change_rest(&self, corner: Option<(i32, i32)>, size: Option<(i32, i32)>) {
        let mut placement = self.placement();
        let stays = match self.hidden.get() {
            true => SW_HIDE,
            false => SW_SHOWMINNOACTIVE,
        };
        placement.showCmd = stays.0 as u32;
        let rest = &mut placement.rcNormalPosition;
        let (width, height) = size.unwrap_or((rest.right - rest.left, rest.bottom - rest.top));
        let (left, top) = corner.map_or((rest.left, rest.top), |(x, y)| {
            let (origin_x, origin_y) = workspace(&RECT {
                left: x,
                top: y,
                right: x + width,
                bottom: y + height,
            });
            (x - origin_x, y - origin_y)
        });
        *rest = RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        // It has a place of its own now, and is no longer maximized.
        placement.flags = WINDOWPLACEMENT_FLAGS(0);
        if self.next_mode.get() == WindowMode::Maximized {
            self.next_mode.set(WindowMode::Normal);
        }
        self.set_placement(&placement);
    }

    fn is_minimized(&self) -> bool {
        // SAFETY: it accepts any handle.
        unsafe { IsIconic(self.window) }.as_bool()
    }

    fn is_maximized(&self) -> bool {
        // SAFETY: it accepts any handle.
        unsafe { IsZoomed(self.window) }.as_bool()
    }

    fn is_fullscreen(&self) -> bool {
        self.look.get().fullscreen
    }

    /// The one that the app knows the window to be on.
    pub(super) fn screen(&self) -> Option<Screen> {
        self.screen.borrow().clone()
    }

    pub(super) fn info(&self) -> PlatformInfo {
        self.info.borrow().clone()
    }

    pub(super) fn is_dark(&self) -> bool {
        self.info.borrow().theme == WindowTheme::Dark
    }

    pub(super) fn is_closed(&self) -> bool {
        self.closed.get()
    }

    /// Ask the system again. The next frame passes on what changed.
    fn update_info(&self) {
        let (plane, screens) = screens::read();
        self.plane.replace(plane);
        let mut info = settings::read();
        info.screens = screens.into();
        if *self.info.borrow() != info {
            self.info.replace(info);
            appearance::set_dark(self.window, self.is_dark());
            self.host.request_redraw();
        }
        self.report_screen();
    }

    pub(super) fn set_cursor(&self, cursor: Cursor) {
        let cursor = cursor::native(cursor);
        if self.cursor.replace(cursor) != cursor && self.pointer.has_cursor() {
            // SAFETY: Windows owns the cursor.
            unsafe { SetCursor(Some(cursor)) };
        }
    }

    /// The outside of a window with this content.
    fn outer_size(&self, (width, height): (u32, u32), dpi: u32) -> (i32, i32) {
        let look = self.look.get();
        let mut frame = RECT {
            right: width as i32,
            bottom: height as i32,
            ..Default::default()
        };
        if look.decorations {
            // SAFETY: the rectangle is valid for the call.
            let _ = unsafe {
                AdjustWindowRectExForDpi(&mut frame, look.style(), false, look.extended(), dpi)
            };
        }
        (frame.right - frame.left, frame.bottom - frame.top)
    }

    fn place(&self, (x, y): (i32, i32), (width, height): (i32, i32), flags: SET_WINDOW_POS_FLAGS) {
        let flags = flags | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
        // SAFETY: a window that is gone only makes the call fail.
        let _ = unsafe { SetWindowPos(self.window, None, x, y, width, height, flags) };
    }

    fn move_to(&self, corner: (i32, i32)) {
        if self.is_fullscreen() {
            return;
        }
        if self.is_put_away() {
            return self.change_rest(Some(corner), None);
        }
        if self.is_maximized() {
            self.show_as(SW_RESTORE);
        }
        self.place(corner, (0, 0), SWP_NOSIZE);
    }

    fn dpi(&self) -> u32 {
        (self.scale() * BASE_DPI).round() as u32
    }

    fn set_content_size(&self, size: (f64, f64)) {
        if self.is_fullscreen() {
            return;
        }
        let size = self.outer_size(to_physical(size, self.scale()), self.dpi());
        if self.is_put_away() {
            return self.change_rest(None, Some(size));
        }
        if self.is_maximized() {
            self.show_as(SW_RESTORE);
        }
        self.place((0, 0), size, SWP_NOMOVE);
    }

    /// Give the window the style of its look, and draw the frame again.
    fn update_style(&self) {
        let look = self.look.get();
        // Windows keeps the state in the same place.
        let mut state = WS_VISIBLE | WS_DISABLED | WS_MINIMIZE;
        // Or the user could restore the window without its app knowing.
        if !look.fullscreen {
            state |= WS_MAXIMIZE;
        }
        // SAFETY: these are the styles of a window of this thread.
        unsafe {
            let state = GetWindowLongW(self.window, GWL_STYLE) as u32 & state.0;
            SetWindowLongW(self.window, GWL_STYLE, (look.style().0 | state) as i32);
            SetWindowLongW(self.window, GWL_EXSTYLE, look.extended().0 as i32);
        }
        self.place((0, 0), (0, 0), SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED);
    }

    fn show_as(&self, how: SHOW_WINDOW_CMD) {
        // SAFETY: a window that is gone only makes the call fail.
        let _ = unsafe { ShowWindow(self.window, how) };
    }

    pub(super) fn show(&self) {
        self.set_visible(true);
    }

    fn set_visible(&self, visible: bool) {
        self.host.set_visible(visible);
        if self.hidden.get() != visible {
            return;
        }
        if visible {
            self.hidden.set(false);
            self.host.request_redraw();
            self.show_as(match self.next_mode.replace(WindowMode::Normal) {
                WindowMode::Minimized => SW_SHOWMINIMIZED,
                WindowMode::Maximized if !self.is_fullscreen() => SW_SHOWMAXIMIZED,
                WindowMode::Fullscreen => {
                    self.set_fullscreen(true);
                    SW_SHOW
                }
                _ if self.is_minimized() || self.is_maximized() => SW_SHOWNORMAL,
                _ => SW_SHOW,
            });
            // Windows adds the button each time.
            if self.skip_taskbar {
                appearance::hide_from_taskbar(self.window);
            }
        } else {
            // Windows activates another app rather than an owner that waits.
            if let Some(owner) = self
                .host
                .owner()
                .filter(|owner| owner.dialog_over().is_none())
                && let Some(owner) = Self::of_host(&owner)
            {
                owner.set_blocked(false);
            }
            self.next_mode.set(match () {
                () if self.is_minimized() => WindowMode::Minimized,
                () if self.is_maximized() => WindowMode::Maximized,
                () => WindowMode::Normal,
            });
            self.hidden.set(true);
            self.show_as(SW_HIDE);
        }
        self.update_unseen();
    }

    /// Show the window, because its app has something to ask or wants it.
    pub(super) fn bring_forward(&self) {
        self.set_visible(true);
        self.come_back();
        // A window that waits for a dialog cannot have the keyboard.
        let dialog = (self.host.dialog_over()).and_then(|dialog| Self::of_host(&dialog));
        if let Some(dialog) = &dialog {
            dialog.come_back();
        }
        let front = dialog.map_or(self.window, |dialog| dialog.window);
        // While the user works in another app, Windows only lets the button in
        // the task bar blink.
        // SAFETY: it accepts any handle.
        let _ = unsafe { SetForegroundWindow(front) };
    }

    /// Undo being minimized. Windows also hides what belongs to a minimized
    /// window.
    fn come_back(&self) {
        if let Some(owner) = self.host.owner().and_then(|owner| Self::of_host(&owner)) {
            owner.come_back();
        }
        if self.is_minimized() && !self.hidden.get() {
            self.show_as(SW_RESTORE);
        }
    }

    /// Another window takes the input from here on, or gives it back. The host
    /// has told the viewport.
    pub(super) fn set_blocked(&self, blocked: bool) {
        if self.blocked.replace(blocked) == blocked {
            return;
        }
        if blocked {
            self.forget_pointer();
        }
        // SAFETY: a window that is gone only makes the call fail.
        let _ = unsafe { EnableWindow(self.window, !blocked) };
    }

    /// The host has shut down by now.
    pub(super) fn close(&self) {
        if self.closed.replace(true) {
            return;
        }
        // The registration has to go before the window does.
        self.drops.take();
        self.forget();
        // SAFETY: the window belongs to this thread. Any that belong to it have
        // closed before.
        unsafe {
            let was_front = GetForegroundWindow() == self.window;
            let _ = DestroyWindow(self.window);
            // Windows itself may prefer another app.
            if let Some(owner) = self.host.owner().filter(|_| was_front)
                && let Some(owner) = Self::of_host(&owner)
            {
                let _ = SetForegroundWindow(owner.window);
            }
        }
    }

    fn forget(&self) {
        let _ = WINDOWS.try_with(|windows| {
            windows.borrow_mut().remove(&(self.window.0 as isize));
        });
    }

    fn set_fullscreen(&self, enable: bool) {
        let mut look = self.look.get();
        // Windows would show it.
        if self.hidden.get() && !look.fullscreen {
            if enable {
                self.next_mode.set(WindowMode::Fullscreen);
            } else if self.next_mode.get() == WindowMode::Fullscreen {
                self.next_mode.set(WindowMode::Normal);
            }
            return;
        }
        if look.fullscreen == enable {
            return;
        }
        look.fullscreen = enable;
        if enable {
            if self.is_minimized() {
                self.show_as(SW_RESTORE);
            }
            self.before_fullscreen.set(Some(self.placement()));
            self.look.set(look);
            self.update_style();
            self.fill_screen();
        } else {
            self.look.set(look);
            self.update_style();
            if let Some(mut before) = self.before_fullscreen.take() {
                let was_maximized = before.showCmd == SW_SHOWMAXIMIZED.0 as u32;
                if self.hidden.get() {
                    if was_maximized && self.next_mode.get() == WindowMode::Normal {
                        self.next_mode.set(WindowMode::Maximized);
                    }
                    before.showCmd = SW_HIDE.0 as u32;
                } else if self.is_minimized() {
                    if was_maximized {
                        before.flags |= WPF_RESTORETOMAXIMIZED;
                    }
                    before.showCmd = SW_SHOWMINNOACTIVE.0 as u32;
                }
                self.set_placement(&before);
            }
        }
        appearance::mark_fullscreen(self.window, enable);
        self.report_mode();
    }

    fn fill_screen(&self) {
        if let Some((screen, _)) = screens::of_window(self.window) {
            let size = (screen.right - screen.left, screen.bottom - screen.top);
            self.place((screen.left, screen.top), size, SWP_FRAMECHANGED);
        }
    }

    pub(super) fn apply(&self, command: WindowCommand) {
        match command {
            WindowCommand::Close => self.host.request_close(),
            // It asks the app, which is still busy with this event.
            WindowCommand::RequestClose => self.post(WM_CLOSE, 0, 0),
            WindowCommand::Quit => app::request_quit(false),
            WindowCommand::Restart => app::request_quit(true),
            WindowCommand::Minimize if self.hidden.get() => {
                self.next_mode.set(WindowMode::Minimized);
            }
            WindowCommand::Maximize if self.hidden.get() => {
                self.next_mode.set(WindowMode::Maximized);
            }
            WindowCommand::Restore if self.hidden.get() => {
                self.next_mode.set(WindowMode::Normal);
            }
            WindowCommand::Minimize => self.show_as(SW_MINIMIZE),
            WindowCommand::Maximize if self.is_fullscreen() => {}
            WindowCommand::Maximize => self.show_as(SW_MAXIMIZE),
            WindowCommand::Restore => {
                if self.is_minimized() {
                    self.show_as(SW_RESTORE);
                }
                if self.is_maximized() && !self.is_fullscreen() {
                    self.show_as(SW_RESTORE);
                }
            }
            WindowCommand::SetFullscreen(enable) => self.set_fullscreen(enable),
            WindowCommand::SetTitle(title) => {
                // SAFETY: Windows copies the title.
                let _ = unsafe { SetWindowTextW(self.window, &HSTRING::from(title)) };
            }
            WindowCommand::SetSize(width, height) => self.set_content_size(wide((width, height))),
            WindowCommand::SetSizeLimits { min, max } => {
                self.limits.set(Limits { min, max });
                // Windows asks for the limits while the size changes.
                if !self.is_fullscreen() && !self.is_maximized() && !self.is_minimized() {
                    let frame = area(self.frame());
                    let size = (frame.width as i32, frame.height as i32);
                    self.place((0, 0), size, SWP_NOMOVE);
                }
            }
            WindowCommand::SetResizable(resizable) => {
                self.look.update(|look| Look { resizable, ..look });
                self.update_style();
            }
            WindowCommand::SetPosition(x, y) => {
                let corner = self.plane.borrow().to_physical((x, y));
                self.move_to(corner);
            }
            WindowCommand::Center => {
                if let Some((_, work)) = screens::of_window(self.window) {
                    let own = area(match self.is_maximized() {
                        true => self.placement().rcNormalPosition,
                        false => self.resting_frame(),
                    });
                    self.move_to(area(work).centered((own.width, own.height)));
                }
            }
            WindowCommand::BringToFront => self.bring_forward(),
            WindowCommand::SetVisible(visible) => self.set_visible(visible),
            WindowCommand::SetAlwaysOnTop(above) => {
                self.look.update(|look| Look { above, ..look });
                let place = if above { HWND_TOPMOST } else { HWND_NOTOPMOST };
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                // SAFETY: a window that is gone only makes the call fail.
                let _ = unsafe { SetWindowPos(self.window, Some(place), 0, 0, 0, 0, flags) };
            }
            WindowCommand::StartMove if !self.is_fullscreen() => self.start_move(),
            WindowCommand::TitleBarDoubleClick
                if self.look.get().resizable && !self.is_fullscreen() =>
            {
                self.show_as(match self.is_maximized() {
                    true => SW_RESTORE,
                    false => SW_MAXIMIZE,
                });
            }
            // One that this host does not know yet.
            _ => {}
        }
    }

    /// Have the message come once Windows is back in the loop.
    pub(super) fn post(&self, message: u32, wparam: usize, lparam: isize) {
        // SAFETY: a window that is gone only makes the call fail.
        let _ = unsafe { PostMessageW(Some(self.window), message, WPARAM(wparam), LPARAM(lparam)) };
    }

    pub(super) fn default_answer(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: only messages that Windows sent come here.
        unsafe { DefWindowProcW(self.window, message, wparam, lparam) }
    }

    /// The size that Windows gave the content. Returns whether it is news.
    fn read_size(&self) -> bool {
        let mut content = RECT::default();
        // SAFETY: the rectangle is valid for the call.
        if unsafe { GetClientRect(self.window, &mut content) }.is_err() {
            return false;
        }
        let size = (content.right as u32, content.bottom as u32);
        if !self.rescaling.get() {
            let (width, height) = wide(size);
            let scale = self.scale();
            self.logical_size.set((width / scale, height / scale));
        }
        self.size.replace(size) != size
    }

    fn report_size(&self) {
        // A minimized window has no content.
        if self.is_minimized() || !self.read_size() {
            return;
        }
        let (width, height) = self.size.get();
        self.push(AppEvent::Resized {
            width,
            height,
            scale: self.scale() as f32,
        });
    }

    fn report_position(&self) {
        // Windows parks minimized windows far away.
        if self.is_minimized() {
            return;
        }
        let frame = self.frame();
        let position = self.plane.borrow().to_logical((frame.left, frame.top));
        if self.position.replace(Some(position)) != Some(position) {
            let (x, y) = position;
            self.push(AppEvent::Moved { x, y });
        }
    }

    fn report_screen(&self) {
        // As for the position.
        if self.is_minimized() {
            return;
        }
        let name = screens::name_of_window(self.window);
        let screens = self.info().screens;
        let screen = (screens.iter()).find(|screen| Some(&screen.name) == name.as_ref());
        let Some(screen) = screen else { return };
        if self.screen.borrow().as_ref() != Some(screen) {
            self.screen.replace(Some(screen.clone()));
            self.push(AppEvent::ScreenChanged(screen.clone()));
        }
    }

    fn report_mode(&self) {
        let mode = if self.is_minimized() {
            WindowMode::Minimized
        } else if self.is_fullscreen() {
            WindowMode::Fullscreen
        } else if self.is_maximized() {
            WindowMode::Maximized
        } else {
            WindowMode::Normal
        };
        if self.mode.replace(mode) != mode {
            self.push(AppEvent::WindowModeChanged(mode));
        }
    }

    /// Tell the app when the window goes out of sight or comes back.
    fn update_unseen(&self) {
        let unseen = self.hidden.get() || self.is_minimized();
        if self.unseen.replace(unseen) != unseen {
            self.push(AppEvent::Occluded(unseen));
            // The system may have dropped the content.
            if !unseen {
                self.host.request_redraw();
            }
        }
    }

    fn scale_changed(&self, dpi: u32, suggested: RECT) {
        let _hold = self.host.hold();
        self.scale.set(f64::from(dpi) / BASE_DPI);
        self.update_info();
        self.push(AppEvent::ScaleFactorChanged {
            scale: self.scale() as f32,
            suggested_size: None,
        });
        self.rescaling.set(true);
        if self.is_fullscreen() {
            self.fill_screen();
        } else {
            let place = area(suggested);
            let size = (place.width as i32, place.height as i32);
            self.place((place.x, place.y), size, SET_WINDOW_POS_FLAGS(0));
        }
        self.rescaling.set(false);
        // SAFETY: a window that is gone only makes the call fail.
        let _ = unsafe { InvalidateRect(Some(self.window), None, false) };
    }

    /// The edge at a place on the screens, if the window has none of its own.
    fn hit_edge(&self, at: POINT) -> Option<u32> {
        let look = self.look.get();
        let hidden = !look.decorations && look.resizable;
        if !hidden || look.fullscreen || self.is_maximized() {
            return None;
        }
        let at = self.to_content(at);
        let edge = edges::at(
            (at.x.into(), at.y.into()),
            wide(self.size.get()),
            self.scale(),
        )?;
        Some(match edge {
            Edge::Top => HTTOP,
            Edge::Bottom => HTBOTTOM,
            Edge::Left => HTLEFT,
            Edge::Right => HTRIGHT,
            Edge::TopLeft => HTTOPLEFT,
            Edge::TopRight => HTTOPRIGHT,
            Edge::BottomLeft => HTBOTTOMLEFT,
            Edge::BottomRight => HTBOTTOMRIGHT,
        })
    }

    /// What the content takes of the window, without decorations.
    fn hide_frame(&self, window: &mut RECT) {
        if self.is_fullscreen() {
        } else if self.is_maximized() {
            // Windows makes it larger than the screen, to hide the borders.
            if let Some((_, work)) = screens::of_rect(window) {
                *window = work;
            }
        } else if self.shadow {
            // It leaves the shadow away unless something is left of the frame.
            window.top += 1;
            window.bottom += 1;
        }
    }

    fn limit_size(&self, limits: &mut MINMAXINFO) {
        let outer = |size| {
            let (x, y) = self.outer_size(to_physical(wide(size), self.scale()), self.dpi());
            POINT { x, y }
        };
        let Limits { min, max } = self.limits.get();
        if let Some(min) = min {
            limits.ptMinTrackSize = outer(min);
        } else if !self.look.get().decorations {
            // Windows leaves room for a title bar.
            limits.ptMinTrackSize = POINT { x: 1, y: 1 };
        }
        if let Some(max) = max {
            limits.ptMaxTrackSize = outer(max);
        }
    }

    /// `None` leaves the message to Windows.
    fn receive(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        const DONE: Option<LRESULT> = Some(LRESULT(0));
        match message {
            WM_CLOSE => app::ask_to_close(&self.host),
            WM_DESTROY => {
                // Not by `close`, which forgets the window first.
                self.closed.set(true);
                self.drops.take();
                self.forget();
                self.host.request_close();
                return None;
            }
            WM_QUERYENDSESSION => return Some(LRESULT(app::may_end_session().into())),
            WM_ENDSESSION => app::session_ended(wparam.0 != 0),
            WM_PAINT => {
                // The background does not wait for the app.
                if !self.host.is_opening() {
                    self.host.render();
                }
                // It marks the content as drawn.
                return None;
            }
            // The next frame covers everything, but the first takes a while.
            WM_ERASEBKGND => {
                if let Some(color) = self.background.filter(|_| self.host.is_opening()) {
                    appearance::fill(self.window, HDC(wparam.0 as *mut c_void), color);
                }
                return Some(LRESULT(1));
            }
            WM_NCCALCSIZE if wparam.0 != 0 && !self.look.get().decorations => {
                // SAFETY: Windows passes these parameters with the message.
                let parameters = unsafe { &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS) };
                self.hide_frame(&mut parameters.rgrc[0]);
            }
            WM_NCHITTEST => return Some(LRESULT(self.hit_edge(point(lparam))? as isize)),
            WM_GETMINMAXINFO if !self.is_fullscreen() => {
                // SAFETY: as above.
                self.limit_size(unsafe { &mut *(lparam.0 as *mut MINMAXINFO) });
            }
            WM_WINDOWPOSCHANGED => {
                self.report_position();
                self.report_screen();
                // Windows only sends `WM_SIZE` if it gets to see this one.
                return None;
            }
            WM_SIZE => {
                let _hold = self.host.hold();
                self.report_size();
                self.report_mode();
                self.update_unseen();
            }
            // Windows would scale the frame along with the content.
            WM_GETDPISCALEDSIZE if !self.is_fullscreen() && !self.is_maximized() => {
                let dpi = wparam.0 as u32;
                let content = to_physical(self.logical_size.get(), f64::from(dpi) / BASE_DPI);
                let (cx, cy) = self.outer_size(content, dpi);
                // SAFETY: as above.
                unsafe { *(lparam.0 as *mut SIZE) = SIZE { cx, cy } };
                return Some(LRESULT(1));
            }
            WM_DPICHANGED => {
                // SAFETY: as above.
                let suggested = unsafe { *(lparam.0 as *const RECT) };
                self.scale_changed(low_word(wparam.0).into(), suggested);
            }
            WM_DISPLAYCHANGE => {
                self.update_info();
                if self.is_fullscreen() {
                    self.fill_screen();
                }
            }
            WM_SETTINGCHANGE
            | WM_THEMECHANGED
            | WM_SYSCOLORCHANGE
            | WM_DWMCOLORIZATIONCOLORCHANGED => {
                self.update_info();
                return None;
            }
            WM_SETCURSOR if u32::from(low_word(lparam.0 as usize)) == HTCLIENT => {
                // SAFETY: Windows owns the cursor.
                unsafe { SetCursor(Some(self.cursor.get())) };
                return Some(LRESULT(1));
            }
            WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => {
                app::enter_modal();
                return None;
            }
            WM_NCLBUTTONDOWN => return Some(self.frame_pressed(wparam, lparam)),
            // The low bits are for Windows itself.
            WM_SYSCOMMAND => match wparam.0 as u32 & 0xfff0 {
                SC_SCREENSAVE | SC_MONITORPOWER
                    if self.is_fullscreen() || screen_request::is_active() => {}
                _ => {
                    app::enter_modal();
                    return None;
                }
            },
            // The menu took the releases.
            WM_EXITMENULOOP => {
                self.keyboard_is_back();
                return None;
            }
            // Windows would beep for a letter that no menu has.
            WM_MENUCHAR => return Some(LRESULT((MNC_CLOSE as isize) << 16)),
            WM_SETFOCUS => {
                // Windows does not tell of a new color profile. The user may
                // come from choosing one.
                if !self.host.is_opening() {
                    self.update_info();
                }
                self.focus_changed(true);
            }
            WM_KILLFOCUS => self.focus_changed(false),
            _ if self.skip_taskbar && message == taskbar_created() => {
                if !self.hidden.get() {
                    appearance::hide_from_taskbar(self.window);
                }
            }
            _ => {
                return (self.receive_pointer(message, wparam, lparam))
                    .or_else(|| self.receive_ime(message, wparam, lparam))
                    .or_else(|| self.receive_key(message, wparam, lparam));
            }
        }
        DONE
    }

    pub(super) fn surface(&self) -> WindowSurface {
        WindowSurface(self.window.0 as isize)
    }

    /// If DirectComposition shows what the viewport draws.
    pub(super) fn visuals(&self) -> Option<Visuals> {
        (self.look.get().composed).then(|| Visuals::new(self.window))
    }
}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        self.close();
    }
}

/// The task bar has started again, and shows every window.
fn taskbar_created() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    // SAFETY: the name ends with a zero.
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

/// The window as a render target, or as the owner of a system dialog. Any
/// thread may use it, and the system copes with a window that is gone.
pub(super) struct WindowSurface(isize);

impl HasWindowHandle for WindowSurface {
    fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, HandleError> {
        let window = NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?;
        let mut handle = Win32WindowHandle::new(window);
        // SAFETY: it asks for the program itself, which stays.
        let instance = unsafe { GetModuleHandleW(None) }.ok();
        handle.hinstance = instance.and_then(|instance| NonZeroIsize::new(instance.0 as isize));
        // SAFETY: the host drops the surface before it closes the window.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

impl HasDisplayHandle for WindowSurface {
    fn display_handle(&self) -> std::result::Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}
