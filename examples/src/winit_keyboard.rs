//! Both winit hosts derive at most one default action per key press.
//! A browser with DOM clipboard listeners delegates clipboard access to them.
use crate::winit_key_map::physical_key_to_rf;
use rfgui::{
    app::AppEvent,
    platform::{
        Clipboard, Key, Modifiers, PlatformInputType, PlatformKeyEvent, PlatformServices,
        PlatformTextInput,
    },
    ui::DispatchOutcome,
    view::Viewport,
};
use winit::event::{ElementState, KeyEvent};

pub(crate) fn translate(view: &Viewport, event: KeyEvent) -> (PlatformKeyEvent, bool) {
    let timestamp = rfgui::time::Instant::now();
    let mods = view.modifiers();
    // Keep the raw text available to App::on_event. Only derive typing
    // from Ctrl+Alt when the selected keyboard layout changed the glyph.
    let text = event.text.as_deref().filter(|text| !text.is_empty());
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    let alt_graph = mods.ctrl()
        && mods.alt()
        && text.is_some_and(|value| {
            use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
            distinct_layout_text(value, event.key_without_modifiers().to_text())
        });
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    let alt_graph = false;
    (
        PlatformKeyEvent {
            key: physical_key_to_rf(&event.physical_key),
            characters: text.map(Into::into),
            modifiers: mods,
            repeat: event.repeat,
            is_composing: view.is_ime_composing(),
            pressed: event.state == ElementState::Pressed,
            timestamp,
        },
        alt_graph,
    )
}

pub(crate) fn dispatch(
    view: &mut Viewport,
    input: &PlatformKeyEvent,
    services: PlatformServices<'_>,
    dom_clipboard: bool,
    alt_graph: bool,
) -> DispatchOutcome {
    if !view.has_host_focus() {
        return DispatchOutcome::default();
    }
    view.dispatch_app_event(
        &AppEvent::Key(input.clone()),
        PlatformServices {
            clipboard: &mut *services.clipboard,
            cursor: &mut *services.cursor,
            redraw: services.redraw,
        },
    );
    let outcome = view.dispatch_platform_key_event_outcome(input);
    if !outcome.allows_default()
        || !input.pressed
        || !view.has_host_focus()
        || input.is_composing
        || view.is_ime_composing()
    {
        return outcome;
    }

    if !dom_clipboard && !input.repeat {
        dispatch_clipboard(view, input, services.clipboard);
    }
    if let Some(text) = input
        .characters
        .as_deref()
        .filter(|s| should_dispatch_text(input.modifiers, s, alt_graph))
    {
        let text = PlatformTextInput {
            text: text.to_owned(),
            input_type: PlatformInputType::Typing,
            is_composing: false,
        };
        view.dispatch_app_event(&AppEvent::TextInput(text.clone()), services);
        view.dispatch_platform_text_input(&text);
    }
    outcome
}

#[cfg(any(test, target_os = "windows", target_os = "linux"))]
fn distinct_layout_text(text: &str, base: Option<&str>) -> bool {
    base.is_some_and(|plain| !plain.eq_ignore_ascii_case(text))
}

fn should_dispatch_text(mods: Modifiers, text: &str, alt_graph: bool) -> bool {
    let mut chars = text.chars();
    let Some(ch) = chars.next() else { return false };
    if chars.next().is_some()
        || ch.is_control()
        || matches!(ch as u32, 0xF700..=0xF8FF)
        || mods.meta()
    {
        return false;
    }
    // AltGr can be reported as Ctrl+Alt. On Apple keyboards Option also
    // produces printable text. Only use the actual text supplied by winit.
    if mods.ctrl() {
        return mods.alt() && alt_graph;
    }
    if !mods.alt() || alt_graph {
        return true;
    }
    #[cfg(target_arch = "wasm32")]
    {
        // Compile-time target_os is unknown for browsers.
        let platform = js_sys::Reflect::get(&js_sys::global(), &"navigator".into())
            .ok()
            .and_then(|n| js_sys::Reflect::get(&n, &"platform".into()).ok())
            .and_then(|value| value.as_string())
            .unwrap_or_default();
        platform.starts_with("Mac") || platform.starts_with("iP")
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        cfg!(any(target_os = "macos", target_os = "ios"))
    }
}

fn dispatch_clipboard(
    view: &mut Viewport,
    input: &PlatformKeyEvent,
    clipboard: &mut dyn Clipboard,
) {
    if !input.modifiers.primary_only() {
        return;
    }
    match input.key {
        Key::KeyC => {
            view.dispatch_copy_event();
        }
        Key::KeyX => {
            view.dispatch_cut_event();
        }
        Key::KeyV => {
            if let Some(text) = clipboard.get().filter(|s| !s.is_empty()) {
                view.dispatch_paste_event(text);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
