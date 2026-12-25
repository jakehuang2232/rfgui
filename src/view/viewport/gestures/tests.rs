use super::*;
use crate::platform::{ContactId, ContactPhase::*};
use crate::style::{Layout, Length, ScrollDirection};
use crate::ui::{ClickEvent, PointerCancelEvent, rsx};
use crate::view::Element as Host;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

fn mount(tree: RsxNode) -> Viewport {
    let mut view = Viewport::new();
    view.set_size(300, 200);
    view.render_rsx(&tree).unwrap();
    view.run_layout_pass();
    view
}

fn send(v: &mut Viewport, t: Instant, ms: u64, id: u64, phase: ContactPhase, position: Point) {
    assert!(v.dispatch_platform_contact(PlatformContact {
        id: ContactId {
            device: 1,
            pointer_id: id,
            pointer_type: PointerType::Touch
        },
        timestamp: t + Duration::from_millis(ms),
        position,
        phase,
        pressure: 1.,
        button: PointerButton::Left
    }));
}

#[derive(Clone, Default)]
struct Log {
    events: Rc<RefCell<Vec<(Gesture, GesturePhase)>>>,
    clicks: Rc<Cell<u32>>,
    cancels: Rc<Cell<u32>>,
}

fn surface() -> (Viewport, Log) {
    let log = Log::default();
    let Log {
        events,
        clicks,
        cancels,
    } = log.clone();
    let v = mount(rsx! {
        <Host style={{width:Length::px(240.),height:Length::px(140.)}}
            on_gesture={move |e:&mut GestureEvent| {
                if e.gesture==Gesture::LongPress { e.meta.mark_handled(); }
                events.borrow_mut().push((e.gesture,e.phase));
            }}
            on_click={move |_:&mut ClickEvent|clicks.set(clicks.get()+1)}
            on_pointer_cancel={move |_:&mut PointerCancelEvent|cancels.set(cancels.get()+1)}
        />
    });
    (v, log)
}

#[test]
fn tap_double_tap_and_stationary_long_press_use_sample_time() {
    let (mut v, log) = surface();
    let t = Instant::now();
    for id in 1..=3 {
        send(&mut v, t, 100 * id, id, Down, (20., 20.));
        if id != 3 {
            send(&mut v, t, 100 * id + 20, id, Up, (21., 20.));
        }
    }
    let deadline = t + Duration::from_millis(800);
    assert_eq!(
        v.gesture_frame_request(),
        AnimationFrameRequest::At(deadline)
    );
    v.tick_gestures(deadline - Duration::from_millis(1));
    assert_eq!(log.events.borrow().len(), 2);
    v.tick_gestures(deadline);
    v.tick_gestures(deadline + Duration::from_millis(10));
    send(&mut v, t, 900, 3, Up, (20., 20.));
    assert_eq!(log.clicks.get(), 2);
    assert_eq!(
        &*log.events.borrow(),
        &[Gesture::Tap, Gesture::DoubleTap, Gesture::LongPress]
            .map(|g| (g, GesturePhase::Recognized))
    );
    assert_eq!(v.gesture_frame_request(), AnimationFrameRequest::None);
}

#[test]
fn returning_to_press_after_75_pixels_never_clicks() {
    let (mut v, log) = surface();
    let t = Instant::now();
    for (ms, phase, x) in [
        (0, Down, 20.),
        (16, Move, 95.),
        (32, Move, 20.),
        (48, Up, 20.),
    ] {
        send(&mut v, t, ms, 1, phase, (x, 20.));
    }
    assert_eq!(log.cancels.get(), 1);
    assert_eq!(log.clicks.get(), 0);
    assert_eq!(
        &*log.events.borrow(),
        &[
            (Gesture::Pan { delta: (75., 0.) }, GesturePhase::Started),
            (Gesture::Pan { delta: (-75., 0.) }, GesturePhase::Changed),
            (Gesture::Pan { delta: (0., 0.) }, GesturePhase::Ended)
        ]
    );
}

#[test]
fn compatibility_press_without_a_gesture_listener_also_rejects_out_and_back() {
    let n = Rc::new(Cell::new(0));
    let calls = n.clone();
    let mut v = mount(
        rsx! {<Host style={{width:Length::px(220.),height:Length::px(120.)}}
        on_click={move |_:&mut ClickEvent|calls.set(calls.get()+1)}/>},
    );
    let t = Instant::now();
    for (ms, phase, x) in [
        (0, Down, 20.),
        (16, Move, 95.),
        (32, Move, 20.),
        (48, Up, 20.),
    ] {
        send(&mut v, t, ms, 1, phase, (x, 20.));
    }
    assert_eq!(n.get(), 0);
}

#[test]
fn two_fingers_share_one_target_and_cancel_the_press_once() {
    let (mut v, log) = surface();
    let t = Instant::now();
    send(&mut v, t, 0, 1, Down, (20., 20.));
    send(&mut v, t, 1, 2, Down, (60., 20.));
    send(&mut v, t, 2, 2, Move, (20., 100.));
    send(&mut v, t, 3, 1, Cancel, (20., 20.));
    send(&mut v, t, 4, 2, Up, (20., 100.));
    assert_eq!(log.cancels.get(), 1);
    assert_eq!(log.clicks.get(), 0);
    let events = log.events.borrow();
    assert_eq!(events.len(), 4);
    for (chunk, phase) in events
        .chunks_exact(2)
        .zip([GesturePhase::Started, GesturePhase::Cancelled])
    {
        assert_eq!(chunk[0], (Gesture::Pinch { scale: 2. }, phase));
        assert_eq!(
            chunk[1],
            (
                Gesture::Rotate {
                    radians: std::f32::consts::FRAC_PI_2
                },
                phase
            )
        );
    }
}

fn scrollable() -> Viewport {
    mount(
        rsx! {<Host style={{width:Length::px(180.),height:Length::px(110.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
            <Host style={{width:Length::px(180.),height:Length::px(1200.)}}/>
        </Host>},
    )
}
fn y(v: &Viewport) -> f32 {
    let arena = v.node_arena();
    arena
        .get(arena.roots()[0])
        .unwrap()
        .element
        .get_scroll_offset()
        .1
}
fn fling(t: Instant) -> Viewport {
    let mut v = scrollable();
    send(&mut v, t, 0, 1, Down, (20., 95.));
    send(&mut v, t, 20, 1, Move, (22., 55.));
    send(&mut v, t, 21, 1, Up, (22., 55.));
    assert_eq!(y(&v), 40.);
    assert_eq!(v.gesture_frame_request(), AnimationFrameRequest::NextFrame);
    v
}

#[test]
fn inertia_depends_on_elapsed_time_and_stops_on_new_input_or_focus_loss() {
    let t = Instant::now();
    let mut a = fling(t);
    let mut b = fling(t);
    for i in 1..=10 {
        a.tick_gestures(t + Duration::from_millis(21 + i * 10));
    }
    b.tick_gestures(t + Duration::from_millis(121));
    let before = y(&a);
    assert!((before - 190.396).abs() < 0.01, "{before}");
    assert!((y(&b) - before).abs() < 0.01);
    send(&mut a, t, 125, 2, Down, (10., 30.));
    b.set_host_focus(false);
    for v in [&mut a, &mut b] {
        v.tick_gestures(t + Duration::from_millis(150));
        assert!((y(v) - before).abs() < 0.01);
        assert_eq!(v.gesture_frame_request(), AnimationFrameRequest::None);
    }
}

#[test]
fn cancelled_or_stationary_release_does_not_start_inertia() {
    for (phase, ms) in [(Cancel, 22), (Up, 200)] {
        let mut v = scrollable();
        let t = Instant::now();
        send(&mut v, t, 0, 1, Down, (20., 95.));
        send(&mut v, t, 20, 1, Move, (22., 55.));
        send(&mut v, t, ms, 1, phase, (22., 55.));
        assert_eq!(v.gesture_frame_request(), AnimationFrameRequest::None);
        assert_eq!(y(&v), 40.);
    }
}

// Times in microseconds so this also exercises JS tasks with sub-ms gaps.
fn release(samples: &[(u64, f32)], up: (u64, f32)) -> (f32, f32) {
    let t = Instant::now();
    let mut v = scrollable();
    send(&mut v, t, 0, 1, Down, (20., 95.));
    for &(us, distance) in samples {
        send(
            &mut v,
            t + Duration::from_micros(us),
            0,
            1,
            Move,
            (20., 95. - distance),
        );
    }
    send(
        &mut v,
        t + Duration::from_micros(up.0),
        0,
        1,
        Up,
        (20., 95. - up.1),
    );
    let velocity = v.input_state.gestures.fling.map_or(0., |f| f.velocity.1);
    (y(&v), velocity)
}

#[test]
fn coalesced_moves_preserve_distance_without_using_the_last_interval() {
    let regular = release(
        &[(16_000, 16.), (32_000, 32.), (48_000, 48.)],
        (50_000, 48.),
    );
    assert!((regular.1 - 1000.).abs() < 0.1);
    for gap in [0, 100] {
        let batched = release(
            &[(16_000, 16.), (48_000 - gap, 32.), (48_000, 48.)],
            (50_000, 48.),
        );
        assert_eq!(batched.0, regular.0);
        assert!((batched.1 - regular.1).abs() < 1., "{gap} us: {batched:?}");
    }
}

#[test]
fn pressure_only_moves_neither_stop_a_swipe_nor_extend_it_through_a_pause() {
    let moving = [(16_000, 16.), (32_000, 32.), (33_000, 32.)];
    assert!((release(&moving, (35_000, 32.)).1 - 1000.).abs() < 0.1);
    let paused = [(16_000, 16.), (32_000, 32.), (68_000, 32.), (108_000, 32.)];
    assert_eq!(release(&paused, (112_000, 32.5)), (32.5, 0.));
}

#[test]
fn up_applies_final_displacement_but_does_not_set_release_velocity() {
    let moves = [(16_000, 16.), (32_000, 32.)];
    for (us, end) in [(32_000, 32.5), (32_100, 31.), (39_000, 32.125)] {
        let (offset, speed) = release(&moves, (us, end));
        assert_eq!(offset, end);
        assert!((speed - 1000.).abs() < 0.1, "{us} us: {speed}");
    }
}

#[test]
fn release_follows_a_reversal_without_treating_a_wobble_as_a_turn() {
    let reversed = [(16_000, 32.), (32_000, 48.), (48_000, 32.), (64_000, 16.)];
    assert!((release(&reversed, (65_000, 16.)).1 + 1000.).abs() < 0.1);
    let wobble = [(16_000, 16.), (32_000, 32.), (35_000, 31.), (48_000, 48.)];
    assert!((release(&wobble, (50_000, 48.)).1 - 1000.).abs() < 0.1);
}

#[test]
fn release_uses_recent_motion_and_requires_a_measurable_time_span() {
    assert_eq!(release(&[(100, 12.)], (200, 12.)).1, 0.);
    let moves = [
        (20_000, 40.),
        (140_000, 50.),
        (160_000, 54.),
        (180_000, 62.),
    ];
    assert!((release(&moves, (183_000, 62.)).1 - 300.).abs() < 0.1);
    assert!((release(&[(10_000, 80.)], (11_000, 80.)).1 - 5000.).abs() < 0.1);
}

#[test]
fn raw_route_survives_scroll_takeover_and_pan_can_override_the_default() {
    use crate::ui::ContactEvent;
    for prevent in [false, true] {
        let raw = Rc::new(RefCell::new(Vec::new()));
        let calls = raw.clone();
        let mut v = mount(rsx! {
            <Host style={{width:Length::px(180.),height:Length::px(110.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}
                on_gesture={move |e:&mut GestureEvent|{
                    if prevent && e.phase==GesturePhase::Started{e.meta.prevent_default();}
                }}>
                <Host style={{width:Length::px(180.),height:Length::px(1200.)}}
                    on_contact={move |e:&mut ContactEvent|calls.borrow_mut().push(e.sample.phase)}/>
            </Host>
        });
        let t = Instant::now();
        for (ms, phase, pos) in [
            (0, Down, 80.),
            (10, Move, 60.),
            (20, Move, 40.),
            (22, Up, 40.),
        ] {
            send(&mut v, t, ms, 1, phase, (20., pos));
        }
        assert_eq!(&*raw.borrow(), &[Down, Move, Move, Up]);
        assert_eq!(y(&v), if prevent { 0. } else { 40. });
    }
}

#[test]
fn disabling_inertia_and_deactivation_clear_frame_work() {
    let t = Instant::now();
    let mut v = fling(t);
    v.set_gesture_config(GestureConfig {
        inertia: false,
        ..v.gesture_config()
    });
    v.tick_gestures(t + Duration::from_millis(51));
    assert_eq!(y(&v), 40.);
    let (mut v, log) = surface();
    send(&mut v, t, 0, 1, Down, (20., 20.));
    v.set_host_focus(false);
    v.tick_gestures(t + Duration::from_secs(1));
    assert_eq!(log.cancels.get(), 1);
    assert!(log.events.borrow().is_empty());
    assert_eq!(v.gesture_frame_request(), AnimationFrameRequest::None);
}

#[test]
fn unclaimed_hold_can_still_scroll_and_a_braking_press_never_clicks() {
    let clicks = Rc::new(Cell::new(0));
    let count = clicks.clone();
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    let mut v = mount(
        rsx! {<Host style={{width:Length::px(180.),height:Length::px(110.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}
        on_gesture={move |e:&mut GestureEvent|log.borrow_mut().push(e.gesture)}
        on_click={move |_:&mut ClickEvent|count.set(count.get()+1)}>
        <Host style={{width:Length::px(180.),height:Length::px(1200.)}}/></Host>},
    );
    let t = Instant::now();
    send(&mut v, t, 0, 1, Down, (20., 90.));
    v.tick_gestures(t + Duration::from_millis(501));
    send(&mut v, t, 530, 1, Move, (20., 60.));
    send(&mut v, t, 550, 1, Move, (20., 30.));
    send(&mut v, t, 555, 1, Move, (22., 30.));
    send(&mut v, t, 560, 1, Up, (22., 30.));
    assert_eq!(y(&v), 60.);
    assert!(v.input_state.gestures.fling.is_some());
    send(&mut v, t, 565, 2, Down, (20., 60.));
    send(&mut v, t, 580, 2, Up, (20., 60.));
    assert!(!events.borrow().contains(&Gesture::Tap));
    assert_eq!(clicks.get(), 0);
    assert!(v.input_state.gestures.fling.is_none());
}

#[test]
fn touch_brakes_smooth_scroll_once_and_leaves_sibling_tracks_running() {
    let log = Log::default();
    let events = log.events.clone();
    let clicks = log.clicks.clone();
    let mut v = mount(rsx! {
        <Host style={{width:Length::px(180.),height:Length::px(180.),layout:Layout::flow().column()}}>
            <Host style={{width:Length::px(160.),height:Length::px(80.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Both}}
                on_gesture={move |e:&mut GestureEvent|events.borrow_mut().push((e.gesture,e.phase))}
                on_click={move |_:&mut ClickEvent|clicks.set(clicks.get()+1)}>
                <Host style={{width:Length::px(300.),height:Length::px(300.)}}/>
            </Host>
            <Host style={{width:Length::px(160.),height:Length::px(80.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
                <Host style={{width:Length::px(150.),height:Length::px(300.)}}/>
            </Host>
        </Host>
    });
    let arena = v.node_arena();
    let children = arena.children_of(arena.roots()[0]);
    let (first, sibling) = (children[0], children[1]);
    let first_id = arena.get(first).unwrap().element.stable_id();
    let sibling_id = arena.get(sibling).unwrap().element.stable_id();
    assert!(v.scroll_chain(first, (20., 30.), true));
    assert!(v.scroll_chain(sibling, (0., 40.), true));
    let t = Instant::now();
    send(&mut v, t, 0, 1, Down, (20., 20.));
    let tracks = &v.transitions.scroll_transition_plugin;
    assert_eq!(tracks.destination(first_id, ScrollAxis::X), None);
    assert_eq!(tracks.destination(first_id, ScrollAxis::Y), None);
    assert_eq!(tracks.destination(sibling_id, ScrollAxis::Y), Some(40.));
    send(&mut v, t, 20, 1, Up, (20., 20.));
    assert!(log.events.borrow().is_empty());
    assert_eq!(log.clicks.get(), 0);
    send(&mut v, t, 40, 2, Down, (20., 20.));
    send(&mut v, t, 60, 2, Up, (20., 20.));
    assert_eq!(
        &*log.events.borrow(),
        &[(Gesture::Tap, GesturePhase::Recognized)]
    );
    assert_eq!(log.clicks.get(), 1);
}

#[test]
fn inertia_stops_at_inner_edge() {
    let mut v = mount(
        rsx! {<Host style={{width:Length::px(180.),height:Length::px(120.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
        <Host style={{width:Length::px(180.),height:Length::px(100.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
        <Host style={{width:Length::px(150.),height:Length::px(145.)}}/>
        </Host><Host style={{height:Length::px(700.)}}/></Host>},
    );
    let t = Instant::now();
    send(&mut v, t, 0, 1, Down, (20., 90.));
    send(&mut v, t, 20, 1, Move, (20., 50.));
    send(&mut v, t, 21, 1, Up, (20., 50.));
    assert!(v.input_state.gestures.fling.is_some());
    v.tick_gestures(t + Duration::from_millis(50));
    assert_eq!(y(&v), 0.);
    let a = v.node_arena();
    assert_eq!(
        a.get(a.children_of(a.roots()[0])[0])
            .unwrap()
            .element
            .get_scroll_offset()
            .1,
        45.
    );
}

#[test]
fn a_trackpad_pinch_belongs_to_where_it_started() {
    let (mut v, log) = surface();
    let mut send = |gesture, phase, position| {
        v.dispatch_app_gesture(&PlatformGestureEvent {
            gesture,
            phase,
            position,
            timestamp: Instant::now(),
        })
    };
    let (pinch, turn) = (PlatformGesture::Pinch, PlatformGesture::Rotate);
    let (inside, outside) = ((20., 20.), (280., 180.));
    assert!(!send(pinch(0.5), GesturePhase::Changed, inside));
    assert!(send(pinch(0.), GesturePhase::Started, inside));
    assert!(send(turn(0.25), GesturePhase::Started, inside));
    assert!(send(pinch(0.5), GesturePhase::Changed, outside));
    assert!(send(turn(0.25), GesturePhase::Ended, inside));
    assert!(send(pinch(1.), GesturePhase::Ended, outside));
    assert!(!send(pinch(1.), GesturePhase::Started, outside));
    assert_eq!(
        *log.events.borrow(),
        [
            (Gesture::Pinch { scale: 1. }, GesturePhase::Started),
            (Gesture::Rotate { radians: 0.25 }, GesturePhase::Started),
            (Gesture::Pinch { scale: 1.5 }, GesturePhase::Changed),
            (Gesture::Rotate { radians: 0.5 }, GesturePhase::Ended),
            (Gesture::Pinch { scale: 3. }, GesturePhase::Ended),
        ]
    );
}
