use super::*;
use crate::platform::{WheelDeltaMode, WheelPhase};
use crate::style::{Layout, Length, ScrollDirection};
use crate::ui::{NodeRef, WheelEvent, rsx};
use crate::view::Element as Host;
use std::{cell::Cell, rc::Rc};

fn nested() -> (Viewport, NodeId, NodeId) {
    let mut v = Viewport::new();
    v.set_size(300, 200);
    let inner = NodeRef::new();
    v.render_rsx(&rsx!{
        <Host style={{width:Length::px(160.),height:Length::px(100.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Both}}>
            <Host style={{width:Length::px(260.),layout:Layout::flow().column()}}>
                <Host node_ref={inner.clone()} style={{width:Length::px(140.),height:Length::px(60.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
                    <Host style={{width:Length::px(120.),height:Length::px(65.)}}/>
                </Host>
                <Host style={{width:Length::px(200.),height:Length::px(400.)}}/>
            </Host>
        </Host>
    }).unwrap();
    v.run_layout_pass();
    let outer = v.node_arena().roots()[0];
    let key = v.node_arena().resolve_node_ref(&inner).unwrap();
    (v, outer, key)
}
fn offset(v: &Viewport, key: NodeId) -> Delta {
    v.node_arena().get(key).unwrap().element.get_scroll_offset()
}
fn wheel(phase: WheelPhase) -> PlatformWheelEvent {
    PlatformWheelEvent {
        position: (25., 22.),
        delta_x: 12.,
        delta_y: 30.,
        phase,
        delta_mode: WheelDeltaMode::Pixel,
        modifiers: Modifiers::CTRL,
        timestamp: Instant::now(),
    }
}

#[test]
fn event_carries_its_own_position_modifiers_and_time_and_can_veto_scroll() {
    let log = Rc::new(Cell::new(None));
    let got = log.clone();
    let mut v = Viewport::new();
    v.set_size(200, 200);
    v.render_rsx(&rsx!{
        <Host on_wheel={move |e:&mut WheelEvent|{
            got.set(Some((e.viewport_x,e.viewport_y,e.modifiers,e.timestamp)));
            e.meta.prevent_default();
        }} style={{width:Length::px(140.),height:Length::px(60.),scroll_direction:ScrollDirection::Vertical}}>
            <Host style={{height:Length::px(200.)}}/>
        </Host>
    }).unwrap();
    v.run_layout_pass();
    let event = wheel(WheelPhase::Momentum);
    assert!(v.dispatch_platform_wheel_event(&event));
    assert_eq!(
        log.get(),
        Some((25., 22., Modifiers::CTRL, event.timestamp))
    );
    assert_eq!(offset(&v, v.node_arena().roots()[0]), (0., 0.));
}

#[test]
fn momentum_consumes_five_transfers_twenty_five_and_preserves_horizontal_motion() {
    let (mut v, outer, inner) = nested();
    assert!(v.dispatch_platform_wheel_event(&wheel(WheelPhase::Momentum)));
    assert_eq!(offset(&v, inner), (0., 5.));
    assert_eq!(offset(&v, outer), (12., 25.));
    assert!(v.scroll_chain(inner, (-30., -20.), false));
    assert_eq!(offset(&v, inner), (0., 0.));
    assert_eq!(offset(&v, outer), (0., 10.));
}

#[test]
fn smooth_bursts_accumulate_before_paint_and_direct_scroll_cancels_the_tracks() {
    let (mut v, outer, inner) = nested();
    let event = wheel(WheelPhase::Changed);
    for _ in 0..2 {
        assert!(v.dispatch_platform_wheel_event(&event));
    }
    let goal = |v: &Viewport, key| {
        v.transitions.scroll_transition_plugin.destination(
            v.node_arena().get(key).unwrap().element.stable_id(),
            ScrollAxis::Y,
        )
    };
    assert_eq!(offset(&v, inner), (0., 0.));
    assert_eq!(goal(&v, inner), Some(5.));
    assert_eq!(goal(&v, outer), Some(55.));
    assert!(v.dispatch_platform_wheel_event(&wheel(WheelPhase::Momentum)));
    assert_eq!(goal(&v, outer), None);
    assert_eq!(goal(&v, inner), None);
}

#[test]
fn partial_direct_motion_preserves_unrelated_parent_track_and_line_config() {
    let (mut v, outer, inner) = nested();
    let owner = v.node_arena().get(outer).unwrap().element.stable_id();
    assert!(v.scroll_chain(outer, (0., 50.), true));
    assert!(v.scroll_chain(inner, (0., 2.), false));
    assert_eq!(
        v.transitions
            .scroll_transition_plugin
            .destination(owner, ScrollAxis::Y),
        Some(50.)
    );
    v.set_wheel_config(crate::app::WheelConfig {
        mouse_line_step: 13.,
        ..Default::default()
    });
    assert!(v.dispatch_platform_wheel_event(&PlatformWheelEvent {
        delta_x: 0.,
        delta_y: 1.,
        delta_mode: WheelDeltaMode::Line,
        ..wheel(WheelPhase::Momentum)
    }));
    assert_eq!(offset(&v, inner).1, 5.);
    assert_eq!(offset(&v, outer).1, 10.);
}

#[test]
fn disabled_leaf_routes_move_and_wheel_to_enabled_parent() {
    let moves = Rc::new(Cell::new(0));
    let got = moves.clone();
    let mut v = Viewport::new();
    v.set_size(200, 200);
    v.render_rsx(&rsx!{
        <Host on_pointer_move={move |_:&mut PointerMoveEvent|got.set(got.get()+1)}
            style={{width:Length::px(140.),height:Length::px(60.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
            <Host disabled style={{width:Length::px(130.),height:Length::px(160.)}}/>
        </Host>}).unwrap();
    v.run_layout_pass();
    v.set_pointer_position_viewport(25., 22.);
    v.dispatch_pointer_move_event();
    assert_eq!(moves.get(), 1);
    let parent = v.node_arena().roots()[0];
    assert_eq!(v.input_state.hovered_node_id, Some(parent));
    assert!(v.dispatch_platform_wheel_event(&wheel(WheelPhase::Momentum)));
    assert_eq!(offset(&v, parent).1, 30.);
}

/// Runs a frame of transitions at `now` and returns where `key` scrolled to.
fn frame(v: &mut Viewport, key: NodeId, now: Instant) -> f32 {
    let (dt, now) = v.transition_timing(now);
    v.run_post_layout_transitions(dt, now);
    offset(v, key).1
}

#[test]
fn a_wheel_step_after_an_idle_period_scrolls_smoothly() {
    let (mut v, outer, _) = nested();
    let start = Instant::now();
    let at = |ms| start + std::time::Duration::from_millis(ms);
    frame(&mut v, outer, at(0));
    // Nothing draws between slow wheel steps, longer than a scroll takes.
    for (step, time) in [1_000, 2_000].into_iter().enumerate() {
        let from = step as f32 * 30.;
        assert!(v.scroll_chain(outer, (0., 30.), true));
        assert_eq!(frame(&mut v, outer, at(time)), from);
        let mut last = from;
        for ms in [50, 100, 150, 200] {
            let next = frame(&mut v, outer, at(time + ms));
            assert!(next > last && next < from + 30., "{last} to {next} at {ms}");
            assert!(next - last < 15., "{last} jumps to {next} at {ms}");
            last = next;
        }
        assert_eq!(frame(&mut v, outer, at(time + 250)), from + 30.);
    }
}

#[test]
fn wheel_steps_every_frame_keep_scrolling() {
    let (mut v, outer, _) = nested();
    let start = Instant::now();
    let mut last = 0.;
    for step in 0..10 {
        assert!(v.scroll_chain(outer, (0., 10.), true));
        let next = frame(
            &mut v,
            outer,
            start + std::time::Duration::from_millis(step * 16),
        );
        assert!(step == 0 || next > last, "stays at {last} in frame {step}");
        last = next;
    }
}
