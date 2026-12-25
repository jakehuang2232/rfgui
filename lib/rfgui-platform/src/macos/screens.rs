//! The screens, measured from the top as the engine does.
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_foundation::NSRect;
use rfgui::platform::Screen;
use rfgui::ui::Rect;

/// The first screen owns the global origin, at its bottom left corner.
pub(super) fn primary_height(mtm: MainThreadMarker) -> Option<f64> {
    let primary = NSScreen::screens(mtm).firstObject()?;
    Some(primary.frame().size.height)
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
        screen
    });
    screens.collect()
}
