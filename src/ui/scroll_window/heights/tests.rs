use super::*;

#[test]
fn sparse_updates_match_a_dense_reference_and_exact_boundaries() {
    let mut heights = Heights::new(257, 24.);
    let mut reference = [24_f64; 257];
    assert!(heights.corrections.is_empty());
    for i in 0..600 {
        let index = i * 101 % reference.len();
        let height = 1. + (i % 97) as f64 * 0.25;
        reference[index] = height;
        heights.update(index, height as f32);
        let mut y = 0.;
        for (row, size) in reference.iter().enumerate() {
            assert_eq!(heights.top(row), y);
            assert_eq!(heights.index_at(y), row);
            y += size;
            assert_eq!(heights.index_at(y - 0.125), row);
        }
        assert_eq!(heights.top(reference.len()), y);
        assert_eq!(heights.index_at(y), reference.len());
    }
}

#[test]
fn first_measurements_do_not_materialize_all_rows() {
    let mut heights = Heights::new(1_000_000, 18.);
    heights.update(50_001, 43.);
    assert!(heights.corrections.len() <= 20);
    assert_eq!(heights.top(1_000_000), 18_000_025.);
    heights.update(50_001, 18.);
    assert!(heights.corrections.is_empty());
    assert_eq!(Heights::new(0, 18.).index_at(0.), 0);
}
