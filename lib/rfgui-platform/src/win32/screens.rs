//! The screens of the system.
use super::screen_colors;
use crate::screen_plane::{Area, Plane};
use rfgui::platform::Screen;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MONITORINFOEXW, MonitorFromPoint, MonitorFromRect,
    MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, MONITORINFOF_PRIMARY};
use windows_core::BOOL;

/// What Windows calls a scale of 1.
pub(super) const BASE_DPI: f64 = 96.;

pub(super) fn area(rect: RECT) -> Area {
    Area {
        x: rect.left,
        y: rect.top,
        width: (rect.right - rect.left).max(0) as u32,
        height: (rect.bottom - rect.top).max(0) as u32,
    }
}

fn info(monitor: HMONITOR) -> Option<MONITORINFOEXW> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: the structure tells its size, which is that of the longer kind.
    let known = unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) };
    known.as_bool().then_some(info)
}

/// The whole screen, and what the task bar leaves of it.
fn areas(monitor: HMONITOR) -> Option<(RECT, RECT)> {
    let info = info(monitor)?.monitorInfo;
    Some((info.rcMonitor, info.rcWork))
}

/// Those of the screen that has most of the window.
pub(super) fn of_window(window: HWND) -> Option<(RECT, RECT)> {
    // SAFETY: it accepts any handle.
    areas(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) })
}

pub(super) fn of_rect(rect: &RECT) -> Option<(RECT, RECT)> {
    // SAFETY: the rectangle is valid for the call.
    areas(unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) })
}

fn name(info: &MONITORINFOEXW) -> String {
    let name = info.szDevice.split(|unit| *unit == 0).next();
    String::from_utf16_lossy(name.unwrap_or_default())
}

/// The name of the screen that has most of the window. No other has the same.
pub(super) fn name_of_window(window: HWND) -> Option<String> {
    // SAFETY: it accepts any handle.
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    info(monitor).map(|info| name(&info))
}

fn scale(monitor: HMONITOR) -> f64 {
    let (mut dpi, mut same) = (0, 0);
    // SAFETY: both pointers are valid for the call.
    let known = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same) };
    known.map_or(1., |()| f64::from(dpi) / BASE_DPI)
}

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
    // SAFETY: `all` passes its list, and waits for this.
    unsafe { &mut *(list.0 as *mut Vec<HMONITOR>) }.push(monitor);
    true.into()
}

fn all() -> Vec<HMONITOR> {
    let mut list = Vec::<HMONITOR>::new();
    // SAFETY: the callback only runs during the call.
    let _ =
        unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM((&raw mut list) as isize)) };
    list
}

/// Without a window.
pub(crate) fn under_pointer() -> Option<Screen> {
    super::app::know_scales();
    let mut pointer = POINT::default();
    // SAFETY: the pointer is valid for the first call. The second accepts any
    // place, and falls back to the main screen.
    let monitor = unsafe {
        let _ = GetCursorPos(&mut pointer);
        MonitorFromPoint(pointer, MONITOR_DEFAULTTOPRIMARY)
    };
    let own = info(monitor).map(|info| name(&info));
    let mut screens = read().1;
    let under = screens
        .iter()
        .position(|screen| Some(&screen.name) == own.as_ref());
    (!screens.is_empty()).then(|| screens.swap_remove(under.unwrap_or(0)))
}

pub(super) fn read() -> (Plane, Vec<Screen>) {
    let mut screens: Vec<_> = (all().into_iter())
        .filter_map(|monitor| Some((info(monitor)?, scale(monitor))))
        .collect();
    let is_main = |info: &MONITORINFOEXW| info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0;
    screens.sort_by_key(|(info, _)| !is_main(info));
    let plane = Plane::new(
        (screens.iter()).map(|(info, scale)| (area(info.monitorInfo.rcMonitor), *scale)),
    );
    let managed = screen_colors::managed();
    let has_hdr = managed.iter().any(|one| one.white_level.is_some());
    let brightest = has_hdr.then(screen_colors::brightest).unwrap_or_default();
    let screens = screens.iter().map(|(info, scale)| {
        let own = area(info.monitorInfo.rcMonitor);
        let mut screen = Screen::default();
        screen.name = name(info);
        screen.frame = plane.part(own, own);
        screen.work_area = plane.part(own, area(info.monitorInfo.rcWork));
        screen.scale_factor = *scale as f32;
        let managed = managed.iter().find(|one| one.device == info.szDevice);
        if let Some(managed) = managed {
            // The profile is not the one that Windows uses then.
            screen.color_managed = true;
            screen.hdr = managed.white_level.is_some();
            screen.white_level = managed.white_level.unwrap_or(1.);
            if screen.hdr {
                let nits = (brightest.iter())
                    .find(|(device, nits)| *device == info.szDevice && *nits > 0.)
                    .map_or(f32::INFINITY, |(_, nits)| *nits);
                screen.max_brightness = (nits / (80. * screen.white_level)).max(1.);
            }
        } else {
            screen.color_profile = screen_colors::profile(&info.szDevice);
        }
        screen
    });
    let screens = screens.collect();
    (plane, screens)
}
