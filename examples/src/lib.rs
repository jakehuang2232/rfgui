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

/// Compiles the examples that coding agents read, and runs the one of testing
/// an app.
#[cfg(doctest)]
mod agent_guide {
    #[doc = include_str!("../../skills/rfgui-app/SKILL.md")]
    mod skill {}
    #[doc = include_str!("../../skills/rfgui-app/references/components.md")]
    mod components {}
    #[doc = include_str!("../../skills/rfgui-app/references/platform.md")]
    mod platform {}
    #[doc = include_str!("../../skills/rfgui-app/references/style.md")]
    mod style {}
    #[doc = include_str!("../../skills/rfgui-app/references/testing.md")]
    mod testing {}
    #[doc = include_str!("../../skills/rfgui-app/references/text-editing.md")]
    mod text_editing {}
    #[doc = include_str!("../../skills/rfgui-app/references/window.md")]
    mod window {}
}
