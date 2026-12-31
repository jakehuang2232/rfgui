use super::*;
use crate::platform::Screen;

fn screen(hdr: bool) -> Option<Screen> {
    Some(Screen {
        hdr,
        ..Screen::default()
    })
}

fn viewport(output: ColorOutput, hdr: bool) -> Viewport {
    let mut view = Viewport::new();
    view.gpu.output.can_extend = true;
    view.set_color_config(ColorConfig {
        output,
        ..ColorConfig::default()
    });
    view.set_screen(screen(hdr));
    view
}

fn is_extended(view: &mut Viewport, asks: bool, now: Instant) -> bool {
    view.choose_output(asks, now);
    view.extended_format().is_some()
}

#[test]
fn output_is_extended_if_the_screen_supports_it_and_something_asks() {
    let now = Instant::now();
    for (output, without, with) in [
        (ColorOutput::Auto, false, true),
        (ColorOutput::Srgb, false, false),
        (ColorOutput::Extended, true, true),
    ] {
        let mut view = viewport(output, true);
        assert_eq!(is_extended(&mut view, false, now), without, "{output:?}");
        assert_eq!(is_extended(&mut view, true, now), with, "{output:?}");

        // Neither the screen nor the surface can be overruled.
        view.set_screen(screen(false));
        assert!(!is_extended(&mut view, true, now), "{output:?}");
        view.set_screen(screen(true));
        view.gpu.output.can_extend = false;
        assert!(!is_extended(&mut view, true, now), "{output:?}");
    }
}

#[test]
fn output_stays_extended_for_a_while_after_the_last_that_asked() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut view = viewport(ColorOutput::Auto, true);
    assert!(is_extended(&mut view, true, at(0)));
    // As long as it asks, there is nothing to wait for.
    assert_eq!(view.output_frame_request(), AnimationFrameRequest::None);
    assert!(is_extended(&mut view, false, at(5000)));
    let until = AnimationFrameRequest::At(at(5000) + HOLD);
    assert_eq!(view.output_frame_request(), until);
    assert!(is_extended(&mut view, false, at(6000)));
    assert_eq!(view.output_frame_request(), until);
    assert!(is_extended(&mut view, true, at(6500)));
    assert!(is_extended(&mut view, false, at(7100)));
    assert!(!is_extended(&mut view, false, at(7100) + HOLD));
    assert_eq!(view.output_frame_request(), AnimationFrameRequest::None);
}
