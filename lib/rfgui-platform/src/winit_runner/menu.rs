//! Native context menus on Windows.
//!
//! Windows only returns once the menu is closed, and hands out the messages of
//! the app itself until then. winit holds back all events while it reports
//! one, so the menu opens from a timer, outside of winit. The timer runs on
//! while the menu is open and keeps the windows alive.
use super::native::{NativeWindow, Shared};
use rfgui::host::{WindowHost, WindowInput};
use rfgui::platform::ContextMenuRequest;
use rfgui::ui::{Menu, MenuEntry};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetSystemMetrics, HMENU, KillTimer, MF_CHECKED,
    MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, SM_MENUDROPALIGNMENT, SetTimer, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx,
};
use windows_core::{HSTRING, PCSTR, PCWSTR, Result, w};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Theme;

/// It does not keep the window from closing.
struct Pending {
    host: Rc<WindowHost>,
    shared: Shared,
    window: HWND,
    /// In physical pixels of the window.
    at: POINT,
    menu: Menu,
    dark: bool,
}

thread_local! {
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
    /// Wakes the loop, which stands still while a menu is open.
    static OPEN: RefCell<Option<Shared>> = const { RefCell::new(None) };
    static DARK: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn is_open() -> bool {
    OPEN.with_borrow(Option::is_some)
}

/// Open the menu once the event is over. Returns false if it cannot.
pub(super) fn show(native: &NativeWindow, request: &ContextMenuRequest) -> bool {
    let window = &native.window;
    let handle = window.window_handle().map(|handle| handle.as_raw());
    let Ok(RawWindowHandle::Win32(handle)) = handle else {
        return false;
    };
    let scale = window.scale_factor();
    let pixels = |at: f32| (f64::from(at) * scale).round() as i32;
    let (x, y) = request.position;
    let pending = Pending {
        host: native.host.clone(),
        shared: native.shared.clone(),
        window: HWND(handle.hwnd.get() as _),
        at: POINT {
            x: pixels(x),
            y: pixels(y),
        },
        menu: request.menu.clone(),
        dark: window.theme() == Some(Theme::Dark),
    };
    let waits = PENDING.replace(Some(pending)).is_some();
    // The menu that is open looks for the next one itself.
    if waits || is_open() {
        return true;
    }
    // SAFETY: the timer belongs to this thread, which runs the event loop.
    let started = unsafe { SetTimer(None, 0, 10, Some(tick)) } != 0;
    if !started {
        PENDING.take();
    }
    started
}

unsafe extern "system" fn tick(_: HWND, _: u32, timer: usize, _: u32) {
    if let Some(shared) = OPEN.with_borrow(Clone::clone) {
        shared.wake();
        return;
    }
    while let Some(pending) = PENDING.take() {
        OPEN.replace(Some(pending.shared.clone()));
        let result = track(&pending);
        OPEN.take();
        let index = result.unwrap_or_else(|error| {
            eprintln!("[warn] could not open a menu: {error}");
            None
        });
        if let Some(index) = index.filter(|_| PENDING.with_borrow(Option::is_none)) {
            pending.host.push(WindowInput::ContextMenuItem(index));
            pending.shared.wake();
        }
    }
    // SAFETY: this is the timer that `show` started.
    let _ = unsafe { KillTimer(None, timer) };
}

fn track(pending: &Pending) -> Result<Option<usize>> {
    follow_dark_mode(pending.dark);
    let menu = Popup::new(&pending.menu, &mut 0)?;
    let mut at = pending.at;
    // SAFETY: the window belongs to this thread, and the menu outlives the
    // call. If the window is gone by now, the call fails.
    let id = unsafe {
        let _ = ClientToScreen(pending.window, &mut at);
        // Tablets can ask for menus on the other side of the hand.
        let side = match GetSystemMetrics(SM_MENUDROPALIGNMENT) {
            0 => TPM_LEFTALIGN,
            _ => TPM_RIGHTALIGN,
        };
        let flags = side | TPM_RETURNCMD | TPM_RIGHTBUTTON;
        TrackPopupMenuEx(menu.0, flags.0, at.x, at.y, pending.window, None).0
    };
    // 0 stands for no item.
    Ok(usize::try_from(id).ok().and_then(|id| id.checked_sub(1)))
}

/// Owns the menus inside it, too.
struct Popup(HMENU);

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: no other menu holds it.
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

impl Popup {
    /// `index` counts the items as [`Menu::items`] does.
    fn new(menu: &Menu, index: &mut usize) -> Result<Self> {
        // SAFETY: Windows copies the labels.
        let this = Self(unsafe { CreatePopupMenu() }?);
        // No separators at the ends, and never two in a row.
        let (mut separator, mut is_empty) = (false, true);
        for entry in menu.entries() {
            let (flags, id, label, inner) = match entry {
                MenuEntry::Item(item) => {
                    *index += 1;
                    let mut flags = MF_STRING;
                    if !item.is_enabled() {
                        flags |= MF_GRAYED;
                    }
                    if item.is_checked() == Some(true) {
                        flags |= MF_CHECKED;
                    }
                    (flags, *index, item.label(), None)
                }
                MenuEntry::Submenu { label, menu } => {
                    let inner = Self::new(menu, index)?;
                    let mut flags = MF_POPUP;
                    if menu.is_empty() {
                        flags |= MF_GRAYED;
                    }
                    (flags, inner.0.0 as usize, label.as_ref(), Some(inner))
                }
                _ => {
                    separator = !is_empty;
                    continue;
                }
            };
            is_empty = false;
            // `&` would underline the next letter, and a tab starts a column.
            let label = HSTRING::from(label.replace('&', "&&").replace('\t', " "));
            unsafe {
                if std::mem::take(&mut separator) {
                    AppendMenuW(this.0, MF_SEPARATOR, 0, PCWSTR::null())?;
                }
                AppendMenuW(this.0, flags, id, &label)?;
            }
            // This menu owns it from here on.
            std::mem::forget(inner);
        }
        Ok(this)
    }
}

/// Menus stay light unless the app asks for more, through functions of
/// uxtheme.dll that Microsoft does not document. Where they are missing, the
/// menu is light.
fn follow_dark_mode(dark: bool) {
    // winit reports a dark window only where Windows has the functions. Once
    // allowed, the menus must hear of the change back to light.
    DARK.set(DARK.get() || dark);
    if !DARK.get() {
        return;
    }
    const SET_PREFERRED_APP_MODE: usize = 135;
    const FLUSH_MENU_THEMES: usize = 136;
    /// Dark if the system is. The first Windows with a dark mode reads it as
    /// `true`, which means the same.
    const ALLOW_DARK: i32 = 1;
    // SAFETY: these are the signatures of the functions with these numbers,
    // as other apps use them. The library stays loaded.
    unsafe {
        let library = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32);
        let Ok(library) = library else { return };
        let find = |number: usize| GetProcAddress(library, PCSTR(number as *const u8));
        let (Some(set), Some(flush)) = (find(SET_PREFERRED_APP_MODE), find(FLUSH_MENU_THEMES))
        else {
            return;
        };
        let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
        let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
        set(ALLOW_DARK);
        flush();
    }
}
