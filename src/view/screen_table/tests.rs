use super::*;

fn table(profile: moxcms::ColorProfile) -> Option<ScreenTable> {
    ScreenTable::new(&ColorProfile::new(profile.encode().unwrap()).unwrap())
}

#[test]
fn only_a_screen_with_other_colors_needs_a_table() {
    assert!(table(moxcms::ColorProfile::new_srgb()).is_none());
    assert!(table(moxcms::ColorProfile::new_gray_with_gamma(2.2)).is_none());
    let damaged = [&[0; 36][..], b"acsp", &[0; 100]].concat();
    assert!(ScreenTable::new(&ColorProfile::new(damaged).unwrap()).is_none());

    let table = table(moxcms::ColorProfile::new_display_p3()).unwrap();
    let last = table.texels.last().unwrap();
    assert!(last.iter().all(|part| (part.to_f32() - 1.).abs() < 0.002));
    // Red of sRGB is not the strongest that this screen has.
    let red = table.texels[ScreenTable::SIZE as usize - 1].map(f16::to_f32);
    let expected = [0.9175, 0.2003, 0.1386, 1.];
    let mut parts = red.iter().zip(expected);
    assert!(parts.all(|(a, b)| (a - b).abs() < 0.003), "{red:?}");
}
