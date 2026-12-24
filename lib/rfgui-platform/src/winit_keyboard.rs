//! Both winit hosts read a key press the same way.
use crate::winit_key_map::physical_key_to_rf;
use rfgui::{
    platform::{Modifiers, PlatformKeyEvent},
    ui::{DefaultShortcut, DispatchOutcome},
    view::Viewport,
};
use winit::event::{ElementState, KeyEvent};

/// Reports the key and returns it with what became of it.
pub(crate) fn dispatch(
    view: &mut Viewport,
    event: KeyEvent,
) -> (PlatformKeyEvent, DispatchOutcome) {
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
    let input = PlatformKeyEvent {
        key: physical_key_to_rf(&event.physical_key),
        characters: text.map(Into::into),
        modifiers: mods,
        repeat: event.repeat,
        is_composing: view.is_ime_composing(),
        pressed: event.state == ElementState::Pressed,
        timestamp: rfgui::time::Instant::now(),
    };
    let outcome = view.dispatch_app_key(&input, typed_text(&input, alt_graph));
    (input, outcome)
}

/// What the key types if nothing else makes use of it.
pub(crate) fn typed_text(input: &PlatformKeyEvent, alt_graph: bool) -> Option<&str> {
    let text = input.characters.as_deref()?;
    should_dispatch_text(input.modifiers, text, alt_graph).then_some(text)
}

pub(crate) fn default_shortcut() -> DefaultShortcut {
    if apple_keyboard() {
        DefaultShortcut::apple()
    } else {
        DefaultShortcut::standard()
    }
}

fn apple_keyboard() -> bool {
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
    !mods.alt() || alt_graph || apple_keyboard()
}

#[cfg(test)]
mod tests;
