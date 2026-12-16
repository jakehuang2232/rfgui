//! Translate the same winit IME stream for native windows and canvas hosts.
use rfgui::platform::{PlatformImePreedit, PlatformServices};
use rfgui::view::Viewport;
use winit::event::Ime;

pub(crate) fn dispatch(viewport: &mut Viewport, ime: Ime, services: PlatformServices<'_>) {
    match ime {
        Ime::Enabled => {
            viewport.dispatch_ime_enabled_event();
        }
        Ime::Disabled => {
            viewport.dispatch_ime_disabled_event();
        }
        Ime::Preedit(text, cursor) => {
            let preedit = PlatformImePreedit {
                text,
                cursor_start: cursor.map(|(start, _)| start),
                cursor_end: cursor.map(|(_, end)| end),
                selection_start: None,
                selection_end: None,
                attributes: Vec::new(),
            };
            viewport.dispatch_app_ime_preedit(&preedit, services);
        }
        Ime::Commit(text) => {
            viewport.dispatch_app_ime_commit(text, services);
        }
    }
}

#[cfg(test)]
mod tests;
