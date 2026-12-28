use super::*;

#[test]
fn a_scrollbar_stays_up_half_a_second_then_fades_out() {
    let start = Instant::now();
    let after = |millis| start + Duration::from_millis(millis);
    let mut bar = ScrollbarVisibility::HIDDEN;
    assert_eq!(
        bar.next_frame(start, Hold::None),
        AnimationFrameRequest::None
    );

    bar.note_use();
    assert_eq!(bar.look().opacity, 1.0, "it takes the pointer at once");
    assert_eq!(
        bar.next_frame(start, Hold::None),
        AnimationFrameRequest::NextFrame
    );
    bar = bar.at(start, Hold::None);
    // Nothing changes until the deadline, so nothing is drawn until then.
    for now in [start, after(499)] {
        bar = bar.at(now, Hold::None);
        assert_eq!(bar.look().opacity, 1.0);
        assert_eq!(
            bar.next_frame(now, Hold::None),
            AnimationFrameRequest::At(after(500))
        );
    }
    bar = bar.at(after(625), Hold::None);
    assert_eq!(bar.look().opacity, 0.5);
    assert_eq!(
        bar.next_frame(after(625), Hold::None),
        AnimationFrameRequest::NextFrame
    );
    // Another use while it fades brings it back, for as long as the first.
    let mut again = bar;
    again.note_use();
    again = again.at(after(625), Hold::None);
    assert_eq!(again.look().opacity, 1.0);
    assert_eq!(
        again.next_frame(after(625), Hold::None),
        AnimationFrameRequest::At(after(1125))
    );
    assert_eq!(bar.at(after(750), Hold::None), ScrollbarVisibility::HIDDEN);
}

#[test]
fn a_held_scrollbar_widens_and_stays_wide_until_it_is_gone() {
    let start = Instant::now();
    let after = |millis| start + Duration::from_millis(millis);
    let mut bar = ScrollbarVisibility::HIDDEN;
    bar.note_use();
    bar = bar.at(start, Hold::None);
    // Near it, the pointer keeps it up as it is.
    bar = bar.at(after(100), Hold::Near);
    assert_eq!((bar.look().opacity, bar.look().expansion), (1.0, 0.0));
    assert_eq!(
        bar.next_frame(after(100), Hold::Near),
        AnimationFrameRequest::None
    );

    // On it from 100 ms on. Once it is wide, no frame is needed.
    for (millis, expansion) in [(100, 0.0), (125, 0.2), (225, 1.0), (9000, 1.0)] {
        bar = bar.at(after(millis), Hold::On);
        let look = bar.look();
        assert_eq!(look.opacity, 1.0);
        assert!((look.expansion - expansion).abs() < 1e-4, "{millis}");
        let request = if expansion < 1.0 {
            AnimationFrameRequest::NextFrame
        } else {
            AnimationFrameRequest::None
        };
        assert_eq!(bar.next_frame(after(millis), Hold::On), request, "{millis}");
    }
    // Let go at 9 s.
    bar.note_use();
    bar = bar.at(after(9000), Hold::None);
    assert_eq!(
        bar.next_frame(after(9000), Hold::None),
        AnimationFrameRequest::At(after(9500))
    );
    bar = bar.at(after(9625), Hold::None);
    assert_eq!((bar.look().opacity, bar.look().expansion), (0.5, 1.0));
    bar = bar.at(after(9750), Hold::None);
    bar.note_use();
    bar = bar.at(after(9750), Hold::None);
    assert_eq!((bar.look().opacity, bar.look().expansion), (1.0, 0.0));
}
