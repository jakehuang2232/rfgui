//! Asks the system for the pointer. winit does not report it while files from
//! another app are dragged over the window.
use winit::window::Window;

/// Physical pixels from the top left corner of the content. Only on X11, since
/// winit reports no files on Wayland.
pub(super) fn position(window: &Window) -> Option<(f32, f32)> {
    use winit::raw_window_handle::{
        HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    };
    use x11_dl::xlib::Xlib;
    thread_local! {
        static XLIB: Option<Xlib> = Xlib::open().ok();
    }
    let RawWindowHandle::Xlib(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    let RawDisplayHandle::Xlib(display) = window.display_handle().ok()?.as_raw() else {
        return None;
    };
    let display = display.display?.as_ptr().cast();
    let (mut root, mut child, mut mask) = (0, 0, 0);
    let (mut root_x, mut root_y, mut x, mut y) = (0, 0, 0, 0);
    XLIB.with(|xlib| {
        let query = xlib.as_ref()?.XQueryPointer;
        // SAFETY: winit keeps the connection and the window open.
        let same_screen = unsafe {
            query(
                display,
                handle.window,
                &mut root,
                &mut child,
                &mut root_x,
                &mut root_y,
                &mut x,
                &mut y,
                &mut mask,
            )
        };
        (same_screen != 0).then_some((x as f32, y as f32))
    })
}
