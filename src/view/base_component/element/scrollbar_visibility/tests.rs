use super::*;

#[test]
fn a_scrollbar_stays_up_half_a_second_then_fades_out() {
    let start = Instant::now();
    let after = |millis| start + Duration::from_millis(millis);
    let mut bar = ScrollbarVisibility::HIDDEN;
    assert_eq!(bar.next_frame(start, false), AnimationFrameRequest::None);

    bar.note_use();
    assert_eq!(bar.look().opacity, 1.0, "it takes the pointer at once");
    assert_eq!(
        bar.next_frame(start, false),
        AnimationFrameRequest::NextFrame
    );
    bar = bar.at(start, false);
    // Nothing changes until the deadline, so nothing is drawn until then.
    for now in [start, after(499)] {
        bar = bar.at(now, false);
        assert_eq!(bar.look().opacity, 1.0);
        assert_eq!(
            bar.next_frame(now, false),
            AnimationFrameRequest::At(after(500))
        );
    }
    bar = bar.at(after(625), false);
    assert_eq!(bar.look().opacity, 0.5);
    assert_eq!(
        bar.next_frame(after(625), false),
        AnimationFrameRequest::NextFrame
    );
    // Another use while it fades brings it back, for as long as the first.
    let mut again = bar;
    again.note_use();
    again = again.at(after(625), false);
    assert_eq!(again.look().opacity, 1.0);
    assert_eq!(
        again.next_frame(after(625), false),
        AnimationFrameRequest::At(after(1125))
    );
    assert_eq!(bar.at(after(750), false), ScrollbarVisibility::HIDDEN);
}

#[test]
fn a_held_scrollbar_widens_and_stays_wide_until_it_is_gone() {
    let start = Instant::now();
    let after = |millis| start + Duration::from_millis(millis);
    let mut bar = ScrollbarVisibility::HIDDEN;
    bar.note_use();
    bar = bar.at(start, false);
    assert_eq!(bar.look().expansion, 0.0);

    // Held from 100 ms on. Once it is wide, no frame is needed.
    for (millis, expansion) in [(100, 0.0), (125, 0.2), (225, 1.0), (9000, 1.0)] {
        bar = bar.at(after(millis), true);
        let look = bar.look();
        assert_eq!(look.opacity, 1.0);
        assert!((look.expansion - expansion).abs() < 1e-4, "{millis}");
        let request = if expansion < 1.0 {
            AnimationFrameRequest::NextFrame
        } else {
            AnimationFrameRequest::None
        };
        assert_eq!(bar.next_frame(after(millis), true), request, "{millis}");
    }
    // Let go at 9 s.
    bar.note_use();
    bar = bar.at(after(9000), false);
    assert_eq!(
        bar.next_frame(after(9000), false),
        AnimationFrameRequest::At(after(9500))
    );
    bar = bar.at(after(9625), false);
    assert_eq!((bar.look().opacity, bar.look().expansion), (0.5, 1.0));
    bar = bar.at(after(9750), false);
    bar.note_use();
    bar = bar.at(after(9750), false);
    assert_eq!((bar.look().opacity, bar.look().expansion), (1.0, 0.0));
}
