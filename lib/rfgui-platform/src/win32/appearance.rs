//! How Windows draws the frame of a window and shows it in the task bar.
use super::config::{Backdrop, Corners, WindowConfigWindows};
use rfgui::app::{AppConfig, WindowIcon};
use rfgui::style::{Color, ColorLike};
use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DWMSBT_MAINWINDOW, DWMSBT_NONE,
    DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND, DWMWCP_ROUNDSMALL,
    DWMWINDOWATTRIBUTE, DwmEnableBlurBehindWindow, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{CreateRectRgn, CreateSolidBrush, DeleteObject, FillRect, HDC};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{ITaskbarList, ITaskbarList2, TaskbarList};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIcon, DestroyIcon, GetClientRect, HICON, ICON_BIG, ICON_SMALL, SendMessageW, WM_SETICON,
};

fn set<T>(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: T) {
    let (at, size) = ((&raw const value).cast::<c_void>(), size_of::<T>() as u32);
    // SAFETY: the value lives for the call and has the size it says. Windows
    // versions that do not know the attribute refuse it.
    let _ = unsafe { DwmSetWindowAttribute(window, attribute, at, size) };
}

pub(super) fn apply(window: HWND, config: &WindowConfigWindows) {
    let backdrop = match config.backdrop {
        Backdrop::Auto => None,
        Backdrop::None => Some(DWMSBT_NONE),
        Backdrop::Mica => Some(DWMSBT_MAINWINDOW),
        Backdrop::MicaAlt => Some(DWMSBT_TABBEDWINDOW),
        Backdrop::Acrylic => Some(DWMSBT_TRANSIENTWINDOW),
    };
    if let Some(backdrop) = backdrop {
        set(window, DWMWA_SYSTEMBACKDROP_TYPE, backdrop);
    }
    let corners = match config.corners {
        Corners::Auto => None,
        Corners::Square => Some(DWMWCP_DONOTROUND),
        Corners::Round => Some(DWMWCP_ROUND),
        Corners::RoundSmall => Some(DWMWCP_ROUNDSMALL),
    };
    if let Some(corners) = corners {
        set(window, DWMWA_WINDOW_CORNER_PREFERENCE, corners);
    }
    for (attribute, color) in [
        (DWMWA_BORDER_COLOR, &config.border_color),
        (DWMWA_CAPTION_COLOR, &config.titlebar_color),
        (DWMWA_TEXT_COLOR, &config.title_color),
    ] {
        if let Some(color) = color {
            set(window, attribute, native_color(color));
        }
    }
    if config.app.transparent {
        see_through(window);
    }
}

fn native_color(color: &Color) -> COLORREF {
    let [red, green, blue, _] = color.to_rgba_u8();
    COLORREF(u32::from_le_bytes([red, green, blue, 0]))
}

/// What an empty frame of the app looks like. The viewport starts with black.
pub(super) fn background(config: &AppConfig) -> COLORREF {
    let color = config.clear_color.as_ref();
    let [red, green, blue, alpha] = color.map_or([0; 4], |color| color.to_rgba_u8());
    let shade = |channel: u8| (u16::from(channel) * u16::from(alpha) / 255) as u8;
    COLORREF(u32::from_le_bytes([
        shade(red),
        shade(green),
        shade(blue),
        0,
    ]))
}

/// Paint the content without the graphics API.
pub(super) fn fill(window: HWND, context: HDC, color: COLORREF) {
    let mut content = RECT::default();
    // SAFETY: Windows passed the context to draw with, and the brush lives
    // until it is no longer used.
    unsafe {
        if GetClientRect(window, &mut content).is_ok() {
            let brush = CreateSolidBrush(color);
            FillRect(context, &content, brush);
            let _ = DeleteObject(brush.into());
        }
    }
}

/// The title bar follows the theme of the system.
pub(super) fn set_dark(window: HWND, dark: bool) {
    set(window, DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark));
}

/// Blurring an empty region is how a window gets an alpha channel.
fn see_through(window: HWND) {
    // SAFETY: Windows copies the region.
    unsafe {
        let nothing = CreateRectRgn(0, 0, -1, -1);
        let blur = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: true.into(),
            hRgnBlur: nothing,
            ..Default::default()
        };
        if let Err(error) = DwmEnableBlurBehindWindow(window, &blur) {
            eprintln!("[warn] the window cannot be transparent: {error}");
        }
        let _ = DeleteObject(nothing.into());
    }
}

pub(super) fn hide_from_taskbar(window: HWND) {
    // SAFETY: the message loop has set up COM on this thread.
    let hidden = unsafe {
        CoCreateInstance::<_, ITaskbarList>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
            .and_then(|list| list.HrInit().and_then(|()| list.DeleteTab(window)))
    };
    if let Err(error) = hidden {
        eprintln!("[warn] could not leave the window out of the task bar: {error}");
    }
}

/// Windows cannot always tell whether the task bar is in the way.
pub(super) fn mark_fullscreen(window: HWND, fullscreen: bool) {
    // SAFETY: as above. Without a task bar there is nothing to do.
    let _ = unsafe {
        CoCreateInstance::<_, ITaskbarList2>(&TaskbarList, None, CLSCTX_INPROC_SERVER).and_then(
            |list| (list.HrInit()).and_then(|()| list.MarkFullscreenWindow(window, fullscreen)),
        )
    };
}

/// The window uses them for as long as it is there.
pub(super) struct Icons([Option<HICON>; 2]);

impl Icons {
    pub(super) fn new(window: HWND, config: &WindowConfigWindows) -> Self {
        let title = config.app.icon.as_ref();
        let taskbar = config.taskbar_icon.as_ref().or(title);
        Self(
            [(ICON_SMALL, title), (ICON_BIG, taskbar)].map(|(place, icon)| {
                let icon = icon.and_then(native_icon)?;
                // SAFETY: the window belongs to this thread.
                unsafe {
                    SendMessageW(
                        window,
                        WM_SETICON,
                        Some(WPARAM(place as usize)),
                        Some(LPARAM(icon.0 as isize)),
                    )
                };
                Some(icon)
            }),
        )
    }
}

impl Drop for Icons {
    fn drop(&mut self) {
        for icon in self.0.into_iter().flatten() {
            // SAFETY: the window that showed it is gone.
            let _ = unsafe { DestroyIcon(icon) };
        }
    }
}

fn native_icon(icon: &WindowIcon) -> Option<HICON> {
    let (width, height) = icon.size();
    let pixels = (icon.rgba().chunks_exact(4))
        .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
        .collect::<Vec<_>>();
    // Unused with an alpha channel, but Windows reads it: one bit for each
    // pixel, in rows of whole words.
    let mask = vec![0u8; width.div_ceil(16) as usize * 2 * height as usize];
    // SAFETY: both buffers have the size that the numbers tell.
    let icon = unsafe {
        CreateIcon(
            None,
            i32::try_from(width).ok()?,
            i32::try_from(height).ok()?,
            1,
            32,
            mask.as_ptr(),
            pixels.as_ptr(),
        )
    };
    icon.inspect_err(|error| eprintln!("[warn] could not use an icon: {error}"))
        .ok()
}
