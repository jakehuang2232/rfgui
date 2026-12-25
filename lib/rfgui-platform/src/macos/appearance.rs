//! The looks that only a macOS window has.
use super::config::{TrafficLights, Vibrancy, WindowConfigMacOS};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSColor, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
    NSVisualEffectState, NSVisualEffectView, NSWindow, NSWindowButton, NSWindowStyleMask,
    NSWindowTabbingMode, NSWindowTitleVisibility,
};
use objc2_foundation::{NSPoint, NSRect, NSString};

const BUTTONS: [NSWindowButton; 3] = [
    NSWindowButton::CloseButton,
    NSWindowButton::MiniaturizeButton,
    NSWindowButton::ZoomButton,
];

pub(super) fn apply(window: &NSWindow, config: &WindowConfigMacOS) {
    window.setTitlebarAppearsTransparent(config.titlebar_transparent);
    if config.title_hidden {
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    }
    window.setDocumentEdited(config.document_edited);
    if config.app.transparent || config.vibrancy.is_some() {
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
    }
    window.setHasShadow(config.shadow.unwrap_or(!config.app.transparent));
    if let Some(name) = &config.tabs {
        window.setTabbingIdentifier(&NSString::from_str(name));
        window.setTabbingMode(NSWindowTabbingMode::Preferred);
    }
    if config.traffic_lights == TrafficLights::Hidden {
        for button in BUTTONS.map(|kind| window.standardWindowButton(kind)) {
            if let Some(button) = button {
                button.setHidden(true);
            }
        }
    }
    place_buttons(window, config.traffic_lights);
}

/// AppKit puts the buttons back whenever it lays out the title bar.
pub(super) fn place_buttons(window: &NSWindow, place: TrafficLights) {
    let TrafficLights::At(x, y) = place else {
        return;
    };
    // The bar is in a window of its own there.
    if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
        return;
    }
    let [Some(close), Some(minimize), Some(zoom)] =
        BUTTONS.map(|kind| window.standardWindowButton(kind))
    else {
        return;
    };
    // SAFETY: only read here, on the main thread, while the window owns them.
    let bar = unsafe { close.superview() };
    let Some(container) = bar.and_then(|bar| unsafe { bar.superview() }) else {
        return;
    };
    let size = close.frame().size;
    let step = minimize.frame().origin.x - close.frame().origin.x;
    // It clips the buttons, so it has to reach below them.
    let height = size.height + 2. * f64::from(y);
    let mut frame = container.frame();
    frame.size.height = height;
    frame.origin.y = window.frame().size.height - height;
    container.setFrame(frame);
    for (index, button) in [close, minimize, zoom].iter().enumerate() {
        let x = f64::from(x) + step * index as f64;
        button.setFrameOrigin(NSPoint::new(x, f64::from(y)));
    }
}

/// `view` above a blur of what is behind the window.
pub(super) fn blurred(
    mtm: MainThreadMarker,
    frame: NSRect,
    vibrancy: Vibrancy,
    view: &NSView,
) -> Retained<NSVisualEffectView> {
    let blur = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
    blur.setMaterial(match vibrancy {
        Vibrancy::Titlebar => NSVisualEffectMaterial::Titlebar,
        Vibrancy::Header => NSVisualEffectMaterial::HeaderView,
        Vibrancy::Sidebar => NSVisualEffectMaterial::Sidebar,
        Vibrancy::Menu => NSVisualEffectMaterial::Menu,
        Vibrancy::Popover => NSVisualEffectMaterial::Popover,
        Vibrancy::Sheet => NSVisualEffectMaterial::Sheet,
        Vibrancy::Hud => NSVisualEffectMaterial::HUDWindow,
        Vibrancy::Window => NSVisualEffectMaterial::WindowBackground,
        Vibrancy::Content => NSVisualEffectMaterial::ContentBackground,
        Vibrancy::UnderWindow => NSVisualEffectMaterial::UnderWindowBackground,
    });
    blur.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    blur.setState(NSVisualEffectState::FollowsWindowActiveState);
    view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    blur.addSubview(view);
    blur
}
