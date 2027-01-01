//! What the user prefers, as the browser tells it.
use rfgui::app::WindowTheme;
use rfgui::platform::PlatformInfo;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::MediaQueryList;
use winit::window::Window;

/// What the browser answers, now and later.
struct Queries {
    dark: Option<MediaQueryList>,
    reduce_motion: Option<MediaQueryList>,
    more_contrast: Option<MediaQueryList>,
    forced_colors: Option<MediaQueryList>,
}

impl Queries {
    fn new() -> Self {
        let query = |query| web_sys::window()?.match_media(query).ok()?;
        Self {
            dark: query("(prefers-color-scheme: dark)"),
            reduce_motion: query("(prefers-reduced-motion: reduce)"),
            more_contrast: query("(prefers-contrast: more)"),
            forced_colors: query("(forced-colors: active)"),
        }
    }

    fn all(&self) -> impl Iterator<Item = &MediaQueryList> {
        let Self {
            dark,
            reduce_motion,
            more_contrast,
            forced_colors,
        } = self;
        [dark, reduce_motion, more_contrast, forced_colors]
            .into_iter()
            .flatten()
    }

    fn info(&self, languages: Arc<[String]>) -> PlatformInfo {
        let matches = |list: &Option<MediaQueryList>| list.as_ref().is_some_and(|l| l.matches());
        let mut info = PlatformInfo::default();
        if matches(&self.dark) {
            info.theme = WindowTheme::Dark;
        }
        info.reduce_motion = matches(&self.reduce_motion);
        info.high_contrast = matches(&self.more_contrast) || matches(&self.forced_colors);
        info.languages = languages;
        info
    }
}

/// Without a canvas.
pub(crate) fn info() -> PlatformInfo {
    Queries::new().info(languages().into())
}

pub(crate) fn languages() -> Vec<String> {
    let languages = web_sys::window().map(|window| window.navigator().languages());
    (languages.into_iter().flatten())
        .filter_map(|language| language.as_string())
        .collect()
}

pub(super) struct Settings {
    queries: Queries,
    languages: Rc<RefCell<Arc<[String]>>>,
    /// Asks for a frame, which then reads them again.
    changed: Closure<dyn FnMut()>,
}

impl Settings {
    pub(super) fn new(window: Arc<Window>) -> Self {
        let known = Rc::new(RefCell::new(languages().into()));
        let changed = {
            let known = known.clone();
            Closure::wrap(Box::new(move || {
                *known.borrow_mut() = languages().into();
                window.request_redraw();
            }) as Box<dyn FnMut()>)
        };
        let listener = changed.as_ref().unchecked_ref();
        if let Some(page) = web_sys::window() {
            let _ = page.add_event_listener_with_callback("languagechange", listener);
        }
        let queries = Queries::new();
        for list in queries.all() {
            let _ = list.add_event_listener_with_callback("change", listener);
        }
        Self {
            queries,
            languages: known,
            changed,
        }
    }

    pub(super) fn info(&self) -> PlatformInfo {
        self.queries.info(self.languages.borrow().clone())
    }
}

impl Drop for Settings {
    fn drop(&mut self) {
        let changed = self.changed.as_ref().unchecked_ref();
        for list in self.queries.all() {
            let _ = list.remove_event_listener_with_callback("change", changed);
        }
        if let Some(page) = web_sys::window() {
            let _ = page.remove_event_listener_with_callback("languagechange", changed);
        }
    }
}
