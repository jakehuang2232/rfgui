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
