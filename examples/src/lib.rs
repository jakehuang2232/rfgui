//! Shared by the example binaries.

/// Uses the bundled Noto Sans where the build leaves out the system's fonts. A
/// browser page declares its own.
pub fn register_fonts() {
    #[cfg(not(any(feature = "system-fonts", target_arch = "wasm32")))]
    {
        rfgui::view::register_font_bytes(include_bytes!("../assets/NotoSans-Regular.ttf"));
        rfgui::view::set_default_font_families("Noto Sans", "Noto Sans", "Noto Sans");
    }
}
