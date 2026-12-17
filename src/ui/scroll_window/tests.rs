use super::*;

#[test]
fn half_open_boundaries_and_clamped_edges() {
    let plan = |offset, overscan| Rows::plan(100_000, 20., 100., offset, overscan).indices;
    assert_eq!(plan(-1., 0), 0..5);
    assert_eq!(plan(0.5, 0), 0..6);
    assert_eq!(plan(20., 0), 1..6);
    assert_eq!(plan(1_000_003., 2), 49_998..50_008);
    assert_eq!(plan(f32::MAX, 2), 99_993..100_000);
    assert_eq!(Rows::plan(2, 15., 200., 99., 2).indices, 0..2);
    assert_eq!(Rows::plan(0, 15., 200., 99., 2).indices, 0..0);
    assert_eq!(Rows::plan(100, 15., 0., 100., 2).indices, 0..0);
}

#[test]
fn range_covers_fractional_offsets_and_is_bounded_by_the_viewport() {
    for pitch in [12.5, 20., 31.25] {
        for height in [1., 120., 220.5] {
            for offset in [0., 0.25, 12.5, 29., 1_100_000.5] {
                let rows = Rows::plan(100_000, pitch, height, offset, 2);
                assert!(rows.top <= offset && rows.last_top >= offset);
                assert!(rows.indices.len() <= (height / pitch).ceil() as usize + 5);
                assert!(rows.indices.start as f32 * pitch <= offset);
                assert!(rows.indices.end as f32 * pitch >= offset + height);
            }
        }
    }
}
