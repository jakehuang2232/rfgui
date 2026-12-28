use super::*;

fn area(x: i32, y: i32, width: u32, height: u32) -> Area {
    Area {
        x,
        y,
        width,
        height,
    }
}

/// Each point comes back from where it went.
fn check(plane: &Plane, places: &[((i32, i32), (i32, i32))]) {
    for &(physical, logical) in places {
        assert_eq!(plane.to_logical(physical), logical, "{physical:?}");
        assert_eq!(plane.to_physical(logical), physical, "{logical:?}");
    }
}

#[test]
fn screens_with_different_scales_neither_overlap_nor_leave_a_gap() {
    let main = area(0, 0, 3840, 2160);
    let left = area(-1920, 540, 1920, 1080);
    let above = area(960, -1440, 2560, 1440);
    // Next to the one above, not to the main one.
    let far = area(3520, -1440, 1920, 1080);
    let plane = Plane::new([(main, 2.), (far, 1.), (left, 1.), (above, 1.25)]);
    assert_eq!(plane.part(main, main), Rect::new(0., 0., 1920., 1080.));
    assert_eq!(
        plane.part(left, left),
        Rect::new(-1920., 270., 1920., 1080.)
    );
    assert_eq!(
        plane.part(above, above),
        Rect::new(480., -1152., 2048., 1152.)
    );
    assert_eq!(plane.part(far, far), Rect::new(2528., -1152., 1920., 1080.));
    let bar = area(0, 2064, 3840, 96);
    assert_eq!(plane.part(main, bar), Rect::new(0., 1032., 1920., 48.));
    check(
        &plane,
        &[
            ((0, 0), (0, 0)),
            ((400, 300), (200, 150)),
            ((-1920, 540), (-1920, 270)),
            ((-1, 600), (-1, 330)),
            ((1085, -1440), (580, -1152)),
            ((3620, -1400), (2628, -1112)),
            // A maximized window reaches over the edge.
            ((-1928, 532), (-1928, 262)),
        ],
    );
}

#[test]
fn the_main_screen_is_where_the_plane_starts() {
    // X11 counts from the leftmost screen instead.
    let plane = Plane::new([
        (area(1920, 0, 1920, 1080), 1.),
        (area(0, 0, 1920, 1080), 1.),
    ]);
    check(&plane, &[((1920, 0), (0, 0)), ((100, 50), (-1820, 50))]);
    // Without any, as on a system that does not tell.
    check(&Plane::default(), &[((30, 40), (30, 40))]);
}

#[test]
fn a_window_in_the_middle() {
    assert_eq!(area(100, 50, 800, 600).centered((400, 700)), (300, 0));
}
