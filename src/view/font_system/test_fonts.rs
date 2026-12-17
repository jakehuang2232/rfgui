//! Unit tests construct layout contexts directly. Act as their font host.
//! The production registration path is tested independently in tests/bundled_font.rs.
use super::*;

pub(super) fn install(ctx: &mut ParleyTextContext) {
    // Existing macOS recording contracts assert exact Helvetica glyph positions.
    // Supply those bytes explicitly with discovery disabled, without shipping them.
    #[cfg(target_os = "macos")]
    {
        static FACE: std::sync::OnceLock<Option<Arc<Vec<u8>>>> = std::sync::OnceLock::new();
        if let Some(face) = FACE.get_or_init(|| {
            std::fs::read("/System/Library/Fonts/Helvetica.ttc")
                .ok()
                .map(Arc::new)
        }) {
            ctx.font
                .collection
                .register_fonts(Blob::new(face.clone()), None);
            set_parley_default_font_families(ctx, "Helvetica", "Helvetica", "Helvetica");
            // IME and soft-wrap cases need full-width CJK glyphs as well.
            static CJK: std::sync::OnceLock<Option<Arc<Vec<u8>>>> = std::sync::OnceLock::new();
            if let Some(face) = CJK.get_or_init(|| {
                std::fs::read("/System/Library/Fonts/Hiragino Sans GB.ttc")
                    .ok()
                    .map(Arc::new)
            }) {
                let fonts = &mut ctx.font.collection;
                fonts.register_fonts(Blob::new(face.clone()), None);
                if let Some(id) = fonts.family_id("Hiragino Sans GB") {
                    fonts.append_generic_families(GenericFamily::SansSerif, std::iter::once(id));
                }
            }
            return;
        }
    }
    let bytes = include_bytes!("../../../examples/assets/NotoSans-Regular.ttf");
    ctx.font
        .collection
        .register_fonts(Blob::new(Arc::new(bytes.as_slice())), None);
    set_parley_default_font_families(ctx, "Noto Sans", "Noto Sans", "Noto Sans");
}
