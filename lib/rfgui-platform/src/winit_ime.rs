//! Translate the same winit IME stream for native windows and canvas hosts.
use rfgui::platform::{ImeCommand, PlatformImePreedit};
use rfgui::view::Viewport;
use winit::{
    dpi::{LogicalPosition, LogicalSize},
    event::Ime,
    window::Window,
};

pub(crate) fn dispatch(viewport: &mut Viewport, ime: Ime) {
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
            viewport.dispatch_app_ime_preedit(&preedit);
        }
        Ime::Commit(text) => {
            viewport.dispatch_app_ime_commit(text);
        }
    }
}

pub(crate) fn apply(window: &Window, command: &ImeCommand) {
    match *command {
        ImeCommand::Enable => window.set_ime_allowed(true),
        ImeCommand::Disable => window.set_ime_allowed(false),
        ImeCommand::SetCursorRect(x, y, w, h) => {
            window.set_ime_cursor_area(LogicalPosition::new(x, y), LogicalSize::new(w, h));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
