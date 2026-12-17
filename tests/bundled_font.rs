//! Exercise a downstream host against the production library, without unit-test fonts.
use rfgui::view::{
    base_component::{LayoutConstraints, Layoutable, Text},
    node_arena::NodeArena,
    register_font_bytes, set_default_font_families,
};

#[test]
fn host_font_supports_intrinsic_text_layout() {
    let font = include_bytes!("../examples/assets/NotoSans-Regular.ttf");
    assert!(register_font_bytes(font));
    assert!(!register_font_bytes(font));
    set_default_font_families("Noto Sans", "Noto Sans", "Noto Sans");
    let measure = |label| {
        let mut text = Text::from_content(label);
        #[cfg(not(feature = "system-fonts"))]
        text.set_font("Unavailable Desktop Family");
        text.measure(
            LayoutConstraints {
                max_width: 480.,
                max_height: 100.,
                viewport_width: 480.,
                viewport_height: 100.,
                percent_base_width: Some(480.),
                percent_base_height: Some(100.),
            },
            &mut NodeArena::new(),
        );
        text.measured_size()
    };
    let (width, height) = measure("Linux");
    assert!(width > 1. && height > 1.);
    assert!(measure("ARM Linux").0 > width);
}
