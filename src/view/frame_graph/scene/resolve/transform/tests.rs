use super::*;

#[test]
fn only_an_exact_translation_is_one() {
    let moved = Mat4::from_translation(Vec3::new(3.5, -2.0, 0.0));
    let mut negative_zero = moved;
    negative_zero.x_axis.y = -0.0;
    negative_zero.z_axis.w = -0.0;
    let mut toward_the_eye = moved;
    toward_the_eye.w_axis.z = 1.0;
    let mut almost_moved = moved;
    almost_moved.x_axis.x = 1.0 + f32::EPSILON;
    let mut projective = moved;
    projective.x_axis.w = f32::MIN_POSITIVE;
    for (matrix, class) in [
        (Mat4::IDENTITY, TransformClass::Translation),
        (moved, TransformClass::Translation),
        (negative_zero, TransformClass::Translation),
        (toward_the_eye, TransformClass::Affine),
        (almost_moved, TransformClass::Affine),
        (Mat4::from_rotation_z(0.5) * moved, TransformClass::Affine),
        (projective, TransformClass::Projective),
    ] {
        assert_eq!(TransformClass::of(matrix), class, "{matrix}");
    }
}
