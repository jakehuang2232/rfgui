//! Native context menus.
//!
//! Windows only returns once the menu is closed, and hands out the messages of
//! the app itself until then. So the menu opens from the message loop, outside
//! of any event.
use super::app;
use super::window::NativeWindow;
use rfgui::host::WindowInput;
use rfgui::platform::ContextMenuRequest;
use rfgui::ui::{Menu, MenuEntry};
use std::cell::Cell;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetSystemMetrics, HMENU, MF_CHECKED, MF_GRAYED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, SM_MENUDROPALIGNMENT, TPM_LEFTALIGN, TPM_RETURNCMD,
    TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx,
};
use windows_core::{HSTRING, PCSTR, PCWSTR, Result, w};

pub(super) fn run(window: &NativeWindow, request: &ContextMenuRequest) {
    if window.is_closed() {
        return;
    }
    let index = track(window, request).unwrap_or_else(|error| {
        eprintln!("[warn] could not open a menu: {error}");
        None
    });
    // The app has asked for another one meanwhile.
    if let Some(index) = index.filter(|_| !app::has_waiting_menu()) {
        window.push(WindowInput::ContextMenuItem(index));
    }
}

fn track(window: &NativeWindow, request: &ContextMenuRequest) -> Result<Option<usize>> {
    follow_dark_mode(window.is_dark());
    let menu = Popup::new(&request.menu, &mut 0)?;
    let pixels = |at: f32| (f64::from(at) * window.scale()).round() as i32;
    let (x, y) = request.position;
    let mut at = POINT {
        x: pixels(x),
        y: pixels(y),
    };
    // SAFETY: the window belongs to this thread, and the menu outlives the
    // call.
    let id = unsafe {
        let _ = ClientToScreen(window.native(), &mut at);
        // Tablets can ask for menus on the other side of the hand.
        let side = match GetSystemMetrics(SM_MENUDROPALIGNMENT) {
            0 => TPM_LEFTALIGN,
            _ => TPM_RIGHTALIGN,
        };
        let flags = side | TPM_RETURNCMD | TPM_RIGHTBUTTON;
        TrackPopupMenuEx(menu.0, flags.0, at.x, at.y, window.native(), None).0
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
    thread_local! {
        static ALLOWED: Cell<bool> = const { Cell::new(false) };
    }
    // Once allowed, the menus must hear of the change back to light.
    if !dark && !ALLOWED.get() {
        return;
    }
    ALLOWED.set(true);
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
