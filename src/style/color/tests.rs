use super::*;
use crate::style::interpolate::Interpolate;

const P3_RED: fn() -> Color = || Color::display_p3(1.0, 0.0, 0.0);

#[test]
fn colors_of_srgb_stay_packed_whichever_way_they_are_given() {
    assert_eq!(size_of::<Color>(), 8);
    let gray = Color::display_p3(0.5, 0.5, 0.5);
    assert_eq!(gray, Color::rgb(128, 128, 128));
    for color in [
        Color::rgb(255, 0, 0),
        Color::rgb(0, 255, 0),
        Color::rgb(3, 90, 255),
    ] {
        let oklch = OklchColor::from_linear_rgba(color.to_rgba_f32());
        assert_eq!(ColorLike::to_color(&oklch), color);
    }
    // Nothing of it shows.
    assert_eq!(P3_RED().with_alpha(0).to_rgba_f32()[3], 0.0);
    assert!(!exceeds_srgb(P3_RED().with_alpha(0).to_rgba_f32()));
}

#[test]
fn other_colors_keep_what_srgb_does_not_have() {
    let red = P3_RED();
    let shown = red.to_rgba_f32();
    let expected = [1.2249, -0.0421, -0.0196, 1.0];
    let mut parts = shown.iter().zip(expected);
    assert!(parts.all(|(a, b)| (a - b).abs() < 0.0005), "{shown:?}");
    assert!(exceeds_srgb(shown));
    assert_eq!(red.to_rgba_u8(), [255, 0, 0, 255]);
    assert_eq!(red.with_alpha(128).to_rgba_u8(), [255, 0, 0, 128]);
    assert_ne!(red, Color::rgb(255, 0, 0));
    assert_ne!(red, Color::display_p3(1.0, 0.1, 0.0));
    assert_eq!(red.to_style_color().to_color(), red);
}

/// A window does not change its output because a button gets darker, or a
/// color turns into another one.
#[test]
fn what_comes_from_srgb_colors_stays_in_srgb() {
    let colors = [
        Color::rgb(255, 0, 0),
        Color::rgb(0, 0, 255),
        Color::rgb(0, 255, 0),
        Color::rgb(0, 200, 255),
    ];
    let oklch = |color: &Color| OklchColor::from_linear_rgba(color.to_rgba_f32());
    for from in &colors {
        for amount in [-0.3, -0.1, 0.1, 0.3] {
            assert!(!exceeds_srgb(darken_color(from, amount).to_rgba_f32()));
        }
        for to in &colors {
            for step in 0..=10 {
                let t = step as f32 / 10.0;
                let mixed = Color::interpolate(from, to, t);
                assert!(!exceeds_srgb(mixed.to_rgba_f32()));
                let (from, to) = (oklch(from).into(), oklch(to).into());
                let mixed = StyleColor::interpolate(&from, &to, t);
                assert!(!exceeds_srgb(mixed.to_rgba_f32()));
            }
        }
    }
    let halfway = Color::interpolate(&P3_RED(), &Color::display_p3(0.9, 0.0, 0.0), 0.5);
    assert!(exceeds_srgb(halfway.to_rgba_f32()));
}
