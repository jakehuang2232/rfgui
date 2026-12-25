//! What the user prefers, as media queries tell it.
use rfgui::app::WindowTheme;
use rfgui::platform::PlatformInfo;
use std::sync::Arc;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::MediaQueryList;
use winit::window::Window;

pub(super) struct Settings {
    dark: Option<MediaQueryList>,
    reduce_motion: Option<MediaQueryList>,
    /// Asks for a frame, which then reads them again.
    changed: Closure<dyn FnMut()>,
}

impl Settings {
    pub(super) fn new(window: Arc<Window>) -> Self {
        let changed = Closure::wrap(Box::new(move || window.request_redraw()) as Box<dyn FnMut()>);
        let query = |query| {
            let list = web_sys::window()?.match_media(query).ok()??;
            let _ =
                list.add_event_listener_with_callback("change", changed.as_ref().unchecked_ref());
            Some(list)
        };
        Self {
            dark: query("(prefers-color-scheme: dark)"),
            reduce_motion: query("(prefers-reduced-motion: reduce)"),
            changed,
        }
    }

    pub(super) fn info(&self) -> PlatformInfo {
        let matches = |list: &Option<MediaQueryList>| list.as_ref().is_some_and(|l| l.matches());
        let mut info = PlatformInfo::default();
        if matches(&self.dark) {
            info.theme = WindowTheme::Dark;
        }
        info.reduce_motion = matches(&self.reduce_motion);
        info
    }
}

impl Drop for Settings {
    fn drop(&mut self) {
        for list in [&self.dark, &self.reduce_motion].into_iter().flatten() {
            let _ = list.remove_event_listener_with_callback(
                "change",
                self.changed.as_ref().unchecked_ref(),
            );
        }
    }
}
