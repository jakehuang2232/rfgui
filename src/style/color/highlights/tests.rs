use super::*;
use crate::style::Color;
use crate::style::ColorLike;

#[test]
fn colorful_is_not_bright() {
    for color in [
        Color::display_p3(1., 0., 0.),
        Color::display_p3(0., 1., 0.),
        Color::rgb(255, 255, 255),
    ] {
        let [r, g, b, _] = color.to_rgba_f32();
        assert!(brightness([r, g, b]) <= 1.0001, "{color:?}");
    }
    assert!((brightness([3.0; 3]) - 3.0).abs() < 0.001);
}

#[test]
fn highlights_keep_their_order_and_reach_the_limit() {
    assert_eq!(Highlights::new(2.0, 4.0), None);
    assert_eq!(Highlights::new(f32::INFINITY, f32::INFINITY), None);
    for (peak, limit) in [(5.0, 1.0), (1.01, 1.0), (50.0, 4.0)] {
        let highlights = Highlights::new(peak, limit).unwrap();
        let fit = |value: f32| highlights.fit([value; 3])[0];
        assert_eq!(fit(limit * 0.5), limit * 0.5);
        assert!((fit(peak) - limit).abs() < 0.001 * limit);
        let steps: Vec<_> = (0..=100)
            .map(|step| fit(peak * step as f32 / 100.0))
            .collect();
        assert!(steps.is_sorted(), "{steps:?}");
    }
    // Hardly over the limit, hardly changed.
    let highlights = Highlights::new(1.01, 1.0).unwrap();
    assert!((highlights.fit([0.9; 3])[0] - 0.9).abs() < 0.01);

    let cut = Highlights::cut(2.0).unwrap();
    let kept = [0.5, 1.9, 2.0, 9.0].map(|value| cut.fit([value; 3])[0]);
    for (kept, expected) in kept.into_iter().zip([0.5, 1.9, 2.0, 2.0]) {
        assert!((kept - expected).abs() < 0.001);
    }
}
