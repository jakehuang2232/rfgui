use super::*;

#[test]
fn the_corners_of_the_square_land_on_the_corners_given() {
    // Seen at an angle, so that no two sides are parallel.
    let quad = [[1.0, 9.0], [8.0, 7.0], [6.0, 2.0], [2.0, 1.0]].map(|[x, y]| DVec2::new(x, y));
    let mapping = from_unit_square(quad).unwrap();
    let square = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for ([x, y], corner) in square.into_iter().zip(quad) {
        let point = mapping * DVec3::new(x, y, 1.0);
        let landed = point.truncate() / point.z;
        assert!(landed.abs_diff_eq(corner, 1e-9), "{landed} is not {corner}");
    }
    assert!(from_unit_square([DVec2::ONE; 4]).is_none());
}
