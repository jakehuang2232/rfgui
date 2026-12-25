//! What the user prefers, as the browser tells it.
use rfgui::app::WindowTheme;
use rfgui::platform::PlatformInfo;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::MediaQueryList;
use winit::window::Window;

pub(super) struct Settings {
    dark: Option<MediaQueryList>,
    reduce_motion: Option<MediaQueryList>,
    more_contrast: Option<MediaQueryList>,
    forced_colors: Option<MediaQueryList>,
    languages: Rc<RefCell<Arc<[String]>>>,
    /// Asks for a frame, which then reads them again.
    changed: Closure<dyn FnMut()>,
}

fn languages() -> Arc<[String]> {
    let languages = web_sys::window().map(|window| window.navigator().languages());
    (languages.into_iter().flatten())
        .filter_map(|language| language.as_string())
        .collect()
}

impl Settings {
    pub(super) fn new(window: Arc<Window>) -> Self {
        let known = Rc::new(RefCell::new(languages()));
        let changed = {
            let known = known.clone();
            Closure::wrap(Box::new(move || {
                *known.borrow_mut() = languages();
                window.request_redraw();
            }) as Box<dyn FnMut()>)
        };
        if let Some(page) = web_sys::window() {
            let _ = page.add_event_listener_with_callback(
                "languagechange",
                changed.as_ref().unchecked_ref(),
            );
        }
        let query = |query| {
            let list = web_sys::window()?.match_media(query).ok()??;
            let _ =
                list.add_event_listener_with_callback("change", changed.as_ref().unchecked_ref());
            Some(list)
        };
        Self {
            dark: query("(prefers-color-scheme: dark)"),
            reduce_motion: query("(prefers-reduced-motion: reduce)"),
            more_contrast: query("(prefers-contrast: more)"),
            forced_colors: query("(forced-colors: active)"),
            languages: known,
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
        info.high_contrast = matches(&self.more_contrast) || matches(&self.forced_colors);
        info.languages = self.languages.borrow().clone();
        info
    }
}

impl Drop for Settings {
    fn drop(&mut self) {
        let changed = self.changed.as_ref().unchecked_ref();
        let lists = [
            &self.dark,
            &self.reduce_motion,
            &self.more_contrast,
            &self.forced_colors,
        ];
        for list in lists.into_iter().flatten() {
            let _ = list.remove_event_listener_with_callback("change", changed);
        }
        if let Some(page) = web_sys::window() {
            let _ = page.remove_event_listener_with_callback("languagechange", changed);
        }
    }
}
