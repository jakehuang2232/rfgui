use super::*;

#[test]
fn a_color_keeps_what_it_does_not_tell() {
    let picked = Hsv {
        hue: 200.0,
        saturation: 0.6,
        value: 0.8,
    };
    let color = picked.color(255);
    assert_eq!(picked.following(color), picked);
    let gray = picked.following(Color::rgb(90, 90, 90));
    assert_eq!((gray.hue, gray.saturation), (200.0, 0.0));
    let black = picked.following(Color::rgb(0, 0, 0));
    assert_eq!(
        (black.hue, black.saturation, black.value),
        (200.0, 0.6, 0.0)
    );
    for rgb in [
        [255, 0, 0],
        [12, 200, 34],
        [3, 4, 250],
        [240, 230, 20],
        [90, 0, 90],
    ] {
        let color = Color::rgb(rgb[0], rgb[1], rgb[2]);
        assert_eq!(Hsv::of(color).color(255), color);
    }
}

#[test]
fn the_triangle_picks_what_it_shows_there_and_the_nearest_from_outside() {
    let triangle = Triangle {
        hue: 75.0,
        radius: 60.0,
    };
    let color = Hsv {
        hue: 75.0,
        saturation: 0.3,
        value: 0.7,
    };
    let picked = triangle.pick(triangle.position(color), color);
    assert!((picked.saturation - 0.3).abs() < 1e-4 && (picked.value - 0.7).abs() < 1e-4);
    // Past the corners.
    for (turn, saturation, value) in [(0.0, 1.0, 1.0), (240.0, 0.0, 1.0)] {
        let picked = triangle.pick(on_circle(75.0 + turn, 100.0), color);
        assert!((picked.saturation - saturation).abs() < 1e-4, "{picked:?}");
        assert!((picked.value - value).abs() < 1e-4, "{picked:?}");
    }
    let black = triangle.pick(on_circle(75.0 + 120.0, 100.0), color);
    assert_eq!((black.saturation, black.value), (0.3, 0.0));
    // Straight across from the middle of the edge between black and white.
    let gray = triangle.pick(on_circle(75.0 + 180.0, 100.0), color);
    assert!(gray.saturation < 1e-4 && (gray.value - 0.5).abs() < 1e-4);
}
