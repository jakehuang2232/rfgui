use super::*;

#[test]
fn only_an_exact_translation_is_one() {
    let moved = Mat4::from_translation(Vec3::new(3.5, -2.0, 1.0));
    let mut almost_moved = moved;
    almost_moved.x_axis.x = 1.0 + f32::EPSILON;
    let mut projective = moved;
    projective.x_axis.w = f32::MIN_POSITIVE;
    for (matrix, class) in [
        (Mat4::IDENTITY, TransformClass::Translation),
        (moved, TransformClass::Translation),
        (almost_moved, TransformClass::Affine),
        (Mat4::from_rotation_z(0.5) * moved, TransformClass::Affine),
        (projective, TransformClass::Projective),
    ] {
        assert_eq!(TransformClass::of(matrix), class, "{matrix}");
    }
}
