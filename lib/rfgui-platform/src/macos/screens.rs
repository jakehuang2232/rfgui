//! The screens, measured from the top as the engine does.
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSScreen, NSWindow};
use objc2_foundation::{NSIntersectionRect, NSRect, NSSize};
use rfgui::platform::{ColorProfile, Screen};
use rfgui::ui::Rect;

/// The first screen owns the global origin, at its bottom left corner.
pub(super) fn primary_height(mtm: MainThreadMarker) -> Option<f64> {
    let primary = NSScreen::screens(mtm).firstObject()?;
    Some(primary.frame().size.height)
}

/// The place in [`all`] of the screen that has most of the window.
pub(super) fn index_of_window(window: &NSWindow, mtm: MainThreadMarker) -> Option<usize> {
    let screens = NSScreen::screens(mtm);
    if let Some(own) = window.screen() {
        return screens.iter().position(|screen| screen == own);
    }
    // AppKit does not tell before the window shows.
    let shared = |screen: Retained<NSScreen>| {
        let NSSize { width, height } = NSIntersectionRect(window.frame(), screen.frame()).size;
        width * height
    };
    let shared = screens.iter().map(shared).enumerate();
    let most = shared.max_by(|(_, a), (_, b)| a.total_cmp(b));
    most.filter(|(_, area)| *area > 0.).map(|(index, _)| index)
}

/// Without a window, so this must not touch `NSApplication`.
pub(crate) fn under_pointer() -> Option<Screen> {
    let mtm = MainThreadMarker::new()?;
    let pointer = NSEvent::mouseLocation();
    let (x, y) = (pointer.x, primary_height(mtm)? - pointer.y);
    let mut screens = all(mtm);
    let under = (screens.iter()).position(|screen| screen.frame.contains(x as f32, y as f32));
    (!screens.is_empty()).then(|| screens.swap_remove(under.unwrap_or(0)))
}

pub(super) fn all(mtm: MainThreadMarker) -> Vec<Screen> {
    let height = primary_height(mtm).unwrap_or_default();
    let from_top = |rect: NSRect| {
        let y = height - rect.origin.y - rect.size.height;
        let [x, y, width, height] =
            [rect.origin.x, y, rect.size.width, rect.size.height].map(|length| length as f32);
        Rect::new(x, y, width, height)
    };
    let screens = NSScreen::screens(mtm).into_iter().map(|native| {
        let mut screen = Screen::default();
        screen.name = native.localizedName().to_string();
        screen.frame = from_top(native.frame());
        screen.work_area = from_top(native.visibleFrame());
        screen.scale_factor = native.backingScaleFactor() as f32;
        screen.color_profile = (native.colorSpace())
            .and_then(|colors| ColorProfile::new(colors.ICCProfileData()?.to_vec()));
        screen.color_managed = true;
        let brightest = native.maximumPotentialExtendedDynamicRangeColorComponentValue();
        screen.max_brightness = brightest.max(1.) as f32;
        screen.hdr = brightest > 1.;
        screen
    });
    screens.collect()
}
