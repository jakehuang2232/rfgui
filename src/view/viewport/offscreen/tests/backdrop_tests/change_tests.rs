//! A `backdrop` on its way from one list to another.
use super::*;
use crate::style::{Animation, Animator, Keyframe};

/// Two colors, and a glass over the edges of both. The window is 100 wide, so
/// 1 vw is a pixel.
fn scene(glass: RsxNode) -> RsxNode {
    rsx! {
        <Element style={{ width: Length::px(100.), height: Length::px(50.) }}>
            <Block place={[0., 0., 30., 50.]} color={Color::hex("#c02040")} />
            <Block place={[60., 0., 40., 50.]} color={Color::hex("#a0ffc0")} />
            {glass}
        </Element>
    }
}

/// With `steps` from the start.
fn still(steps: &[Backdrop]) -> ImageData {
    let steps = steps.to_vec();
    shown(move || scene(rsx! { <Glass place={[20., 5., 60., 40.]} backdrop={steps.clone()} /> }))
}

struct Changing {
    view: Viewport,
    steps: Rc<RefCell<Vec<Backdrop>>>,
}

impl Changing {
    /// Any change of `backdrop` takes 400 ms.
    fn open(property: TransitionProperty, steps: &[Backdrop], hover: &[Backdrop]) -> Self {
        let steps = Rc::new(RefCell::new(steps.to_vec()));
        let (shown, hover) = (Rc::clone(&steps), hover.to_vec());
        let mut view = open(move || {
            let backdrop = shown.borrow().clone();
            let hover = if hover.is_empty() {
                backdrop.clone()
            } else {
                hover.clone()
            };
            scene(rsx! {
                <Element style={{
                    position: at([20., 5.]),
                    width: Length::px(60.),
                    height: Length::px(40.),
                    backdrop: backdrop,
                    transition: Transition::new(property, 400).linear(),
                    hover: { backdrop: hover },
                }} />
            })
        });
        view.set_clear_color(Box::new(Color::hex("#000000")));
        view.advance(Duration::ZERO);
        Self { view, steps }
    }

    fn change_to(&mut self, steps: &[Backdrop]) {
        *self.steps.borrow_mut() = steps.to_vec();
        self.view.needs_rebuild = true;
        self.view.advance(Duration::ZERO);
    }

    #[track_caller]
    fn assert_after(&mut self, ms: u64, steps: &[Backdrop]) {
        self.view.advance(Duration::from_millis(ms));
        let picture = self.view.picture().unwrap();
        let expected = still(steps);
        let pairs = picture.pixels().iter().zip(expected.pixels());
        let most = pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(most <= 2, "{steps:?} differs by {most}");
    }
}

#[test]
fn effects_come_change_and_go_bit_by_bit() {
    let dark = Backdrop::brightness;
    let mut glass = Changing::open(TransitionProperty::Backdrop, &[], &[]);
    glass.change_to(&[Backdrop::blur(Length::vw(8.)), dark(0.5)]);
    glass.assert_after(0, &[]);
    glass.assert_after(200, &[blur(4.), dark(0.75)]);
    glass.assert_after(200, &[blur(8.), dark(0.5)]);

    glass.change_to(&[blur(4.)]);
    glass.assert_after(200, &[blur(6.), dark(0.75)]);
    // Back again, from where it is.
    glass.change_to(&[blur(8.), dark(0.5)]);
    glass.assert_after(200, &[blur(7.), dark(0.625)]);
    glass.change_to(&[]);
    glass.assert_after(400, &[]);
    glass.view.advance(Duration::ZERO);
    assert!(!glass.view.redraw_was_requested, "it ended");
}

#[test]
fn different_effects_change_at_once() {
    let (dark, gray) = (Backdrop::brightness(0.5), Backdrop::saturate(0.));
    let mut glass = Changing::open(TransitionProperty::All, &[], &[]);
    glass.change_to(&[dark]);
    glass.assert_after(200, &[Backdrop::brightness(0.75)]);
    glass.change_to(&[gray]);
    glass.assert_after(0, &[gray]);
    glass.assert_after(200, &[gray]);
}

#[test]
fn hovering_changes_it_and_leaving_brings_it_back() {
    let mut glass = Changing::open(TransitionProperty::Backdrop, &[blur(8.)], &[blur(2.)]);
    let hover = |glass: &mut Changing, x| {
        let pointer = PlatformPointerEvent::mouse(Pointer::Move { x, y: 25. });
        glass.view.dispatch_platform_pointer_event(&pointer);
        glass.view.advance(Duration::ZERO);
    };
    hover(&mut glass, 50.);
    glass.assert_after(200, &[blur(5.)]);
    glass.assert_after(200, &[blur(2.)]);
    hover(&mut glass, 95.);
    glass.assert_after(200, &[blur(5.)]);
    glass.assert_after(200, &[blur(8.)]);
}

#[test]
fn keyframes_change_it() {
    let steps: Rc<RefCell<Vec<Backdrop>>> = Rc::default();
    let shown = Rc::clone(&steps);
    let mut view = open(move || {
        let animator = (!shown.borrow().is_empty()).then(|| {
            let frames = [
                Keyframe::new(0., style! { backdrop: blur(0.) }),
                Keyframe::new(1., style! { backdrop: shown.borrow().clone() }),
            ];
            Animator::new([Animation::new(frames)])
                .duration(400)
                .linear()
        });
        scene(rsx! {
            <Element style={{
                position: at([20., 5.]),
                width: Length::px(60.),
                height: Length::px(40.),
                animator: animator,
            }} />
        })
    });
    view.set_clear_color(Box::new(Color::hex("#000000")));
    view.advance(Duration::ZERO);
    let mut glass = Changing { view, steps };
    glass.change_to(&[Backdrop::blur(Length::vw(8.))]);
    glass.assert_after(200, &[blur(4.)]);
    glass.assert_after(200, &[]);
}
