use super::*;

const fn blur(radius: f32) -> Backdrop {
    Backdrop::blur(Length::px(radius))
}

fn look(steps: &[Backdrop]) -> BackdropLook {
    BackdropLook::of(steps, [0.0; 2]).unwrap()
}

/// `color` through the changes after the last blur.
fn seen(steps: &[Backdrop], color: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = color;
    let rows = look(steps).colors.unwrap();
    rows.map(|row| (0..3).map(|k| row[k] * [r, g, b][k]).sum::<f32>() + row[3])
}

fn assert_near(left: [f32; 3], right: [f32; 3]) {
    let is_near = left.iter().zip(right).all(|(a, b)| (a - b).abs() < 1e-5);
    assert!(is_near, "{left:?} is not {right:?}");
}

#[test]
fn colors_change_in_the_order_given() {
    let (bright, flat) = (Backdrop::brightness(2.0), Backdrop::contrast(0.5));
    assert_near(seen(&[bright, flat], [0.2, 0.4, 0.5]), [0.45, 0.65, 0.75]);
    assert_near(seen(&[flat, bright], [0.2, 0.4, 0.5]), [0.7, 0.9, 1.0]);
    let gray = 0.2126 * 0.2 + 0.7152 * 0.4 + 0.0722 * 0.5;
    assert_near(seen(&[Backdrop::saturate(0.0)], [0.2, 0.4, 0.5]), [gray; 3]);
}

#[test]
fn blurs_join_unless_colors_change_between_them() {
    let joined = look(&[blur(3.0), blur(4.0), Backdrop::brightness(2.0)]);
    assert_eq!(joined.blurs.len(), 1);
    assert_eq!(joined.blurs[0].radius, 5.0);
    assert!(joined.blurs[0].colors.is_none() && joined.colors.is_some());

    let apart = look(&[blur(3.0), Backdrop::brightness(2.0), blur(4.0)]);
    assert_eq!(apart.blurs.len(), 2);
    assert!(apart.blurs[1].colors.is_some() && apart.colors.is_none());
}

#[test]
fn steps_that_change_nothing_leave_nothing() {
    let nothing = [
        blur(0.0),
        blur(-4.0),
        blur(f32::NAN),
        Backdrop::brightness(1.0),
        Backdrop::contrast(f32::INFINITY),
        Backdrop::saturate(f32::NAN),
        Backdrop::glass(Glass::new().depth(Length::px(-1.0))),
        Backdrop::glass(Glass::new().refraction(f32::NAN).highlight(0.0)),
    ];
    assert_eq!(BackdropLook::of(&nothing, [0.0; 2]), None);
    // A negative amount counts as zero.
    assert_near(seen(&[Backdrop::brightness(-1.0)], [0.5; 3]), [0.0; 3]);
    let huge = look(&[Backdrop::contrast(f32::MAX); 8]).colors.unwrap();
    assert!(huge.iter().flatten().all(|value| value.is_finite()));
}

#[test]
fn lists_blend_unless_effects_at_the_same_place_differ() {
    let (gray, dark) = (Backdrop::saturate(0.0), Backdrop::brightness(0.5));
    let blend = |from: &[Backdrop], to: &[Backdrop]| {
        BackdropLook::of(&Backdrop::blend(from, to, 0.5)?, [0.0; 2])
    };
    let halfway = look(&[blur(3.0), Backdrop::saturate(0.5)]);
    assert_eq!(blend(&[blur(2.0)], &[blur(4.0), gray]), Some(halfway));
    assert_eq!(blend(&[blur(2.0), gray], &[blur(2.0), dark]), None);

    let (from, to) = (vec![gray], vec![dark]);
    let at = |t| Vec::<Backdrop>::interpolate(&from, &to, t);
    assert_eq!([at(0.0), at(0.4)], [from.clone(), from.clone()]);
    assert_eq!([at(0.6), at(1.0)], [to.clone(), to.clone()]);
}

#[test]
fn glass_comes_after_the_rest_and_grows_out_of_nothing() {
    let glass = Glass::new().light(Angle::deg(90.0));
    let (sharp, dark) = (Backdrop::glass(glass), Backdrop::brightness(0.5));
    let first = look(&[sharp, dark]);
    assert_eq!(first, look(&[dark, sharp]));
    let [x, y] = first.glass.unwrap().light;
    assert_near([x, y, 0.0], [1.0, 0.0, 0.0]);
    assert!(Backdrop::glass(glass.depth(Length::vw(10.0))).depends_on_viewport());

    let blend = |from: &[Backdrop], t| {
        BackdropLook::of(&Backdrop::blend(from, &[sharp], t).unwrap(), [0.0; 2])
    };
    assert_eq!(blend(&[], 0.0), None);
    let halfway = blend(&[], 0.5).and_then(|look| look.glass).unwrap();
    assert_eq!(
        [halfway.depth, halfway.refraction, halfway.highlight],
        [20.0, 0.5, 0.3]
    );
    let other = Backdrop::glass(glass.light(Angle::deg(-90.0)));
    let [x, y] = blend(&[other], 0.5).unwrap().glass.unwrap().light;
    assert_near([x, y, 0.0], [0.0, -1.0, 0.0]);
}
