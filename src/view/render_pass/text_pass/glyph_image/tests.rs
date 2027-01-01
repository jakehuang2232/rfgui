use super::*;

fn draw(imager: &mut GlyphImager, font: &ParleyFontData, letter: char, hints: bool) -> Image {
    let charmap = FontRef::new(font.data.data()).unwrap().charmap();
    let outline = GlyphOutline {
        font,
        glyph_id: charmap.map(letter).unwrap().to_u32(),
        size: 15.0,
        coords: &[],
        skew: 0,
        hints,
    };
    imager.draw(&outline).unwrap()
}

/// How much of the ink is in pixels that are covered only in part, on the
/// column through the middle.
fn blur(image: &Image) -> f32 {
    let width = image.placement.width as usize;
    let column = image.data.iter().skip(width / 2).step_by(width);
    let (mut partly, mut all) = (0.0, 0.0);
    for coverage in column.map(|&value| f32::from(value)) {
        all += coverage;
        partly += if coverage < 230.0 { coverage } else { 0.0 };
    }
    partly / all
}

#[test]
fn a_font_without_instructions_is_fitted_to_the_rows_of_pixels() {
    let data = include_bytes!("../../../../../examples/assets/NotoSans-Regular.ttf");
    let font = ParleyFontData::new(data.to_vec().into(), 0);
    assert!(!has_instructions(&FontRef::new(font.data.data()).unwrap()));
    let imager = &mut GlyphImager::default();
    let plain = draw(imager, &font, 'E', false);
    let fitted = draw(imager, &font, 'E', true);

    assert!(
        blur(&fitted) < blur(&plain) * 0.6,
        "{} {}",
        blur(&fitted),
        blur(&plain)
    );
    // It stands on the line as before, and is as wide.
    assert!((fitted.placement.top - plain.placement.top).abs() <= 1);
    assert_eq!(fitted.placement.left, plain.placement.left);
    assert_eq!(fitted.placement.width, plain.placement.width);
}
