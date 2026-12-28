//! Translate the same winit IME stream for native windows and canvas hosts.
use rfgui::host::WindowInput;
use rfgui::platform::{ImeCommand, PlatformImePreedit};
use winit::{
    dpi::{LogicalPosition, LogicalSize},
    event::Ime,
    window::Window,
};

pub(crate) fn input(ime: Ime) -> WindowInput {
    match ime {
        Ime::Enabled => WindowInput::ImeEnabled,
        Ime::Disabled => WindowInput::ImeDisabled,
        Ime::Preedit(text, cursor) => WindowInput::ImePreedit(PlatformImePreedit {
            text,
            cursor_start: cursor.map(|(start, _)| start),
            cursor_end: cursor.map(|(_, end)| end),
            selection_start: None,
            selection_end: None,
            attributes: Vec::new(),
        }),
        Ime::Commit(text) => WindowInput::ImeCommit(text),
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
