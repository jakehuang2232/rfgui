use super::*;
use crate::platform::{WheelDeltaMode, WheelPhase};
use crate::style::{Cursor, Layout, Length, ScrollDirection};
use crate::ui::{NodeRef, WheelEvent, rsx};
use crate::view::{Element as Host, TextArea};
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
fn motion_consumes_five_transfers_twenty_five_and_preserves_horizontal_motion() {
    let (mut v, outer, inner) = nested();
    v.gesture_config.smooth_wheel = false;
    assert!(v.dispatch_platform_wheel_event(&wheel(WheelPhase::Changed)));
    assert_eq!(offset(&v, inner), (0., 5.));
    assert_eq!(offset(&v, outer), (12., 25.));
    assert!(v.scroll_chain(inner, (-30., -20.), false));
    assert_eq!(offset(&v, inner), (0., 0.));
    assert_eq!(offset(&v, outer), (0., 10.));
}

#[test]
fn momentum_stays_with_the_container_the_fingers_scrolled_last() {
    let (mut v, outer, inner) = nested();
    v.gesture_config.smooth_wheel = false;
    let send =
        |v: &mut Viewport, delta_y, phase| v.dispatch_platform_wheel_event(&down(delta_y, phase));
    // It ends at the edge of the inner one.
    send(&mut v, 0., WheelPhase::Began);
    send(&mut v, 2., WheelPhase::Changed);
    send(&mut v, 0., WheelPhase::Ended);
    assert!(send(&mut v, 30., WheelPhase::Momentum));
    assert!(!send(&mut v, 30., WheelPhase::Momentum));
    assert_eq!(offset(&v, inner), (0., 5.));
    assert_eq!(offset(&v, outer), (0., 0.));

    // The next gesture starts at that edge, so it scrolls the outer one. The
    // inner one comes back under the pointer and does not take over.
    send(&mut v, 0., WheelPhase::Began);
    send(&mut v, 80., WheelPhase::Changed);
    assert_eq!(offset(&v, outer), (0., 80.));
    send(&mut v, -10., WheelPhase::Changed);
    assert!(send(&mut v, -70., WheelPhase::Momentum));
    assert!(!send(&mut v, -30., WheelPhase::Momentum));
    assert_eq!(offset(&v, inner), (0., 5.));
    assert_eq!(offset(&v, outer), (0., 0.));

    // Without fingers before it, the first container it moves keeps it.
    send(&mut v, 0., WheelPhase::Began);
    assert!(send(&mut v, -30., WheelPhase::Momentum));
    assert!(!send(&mut v, -30., WheelPhase::Momentum));
    assert_eq!(offset(&v, inner), (0., 0.));
}

#[test]
fn an_element_that_momentum_brings_under_the_pointer_cannot_stop_it() {
    let mut v = Viewport::new();
    v.set_size(200, 200);
    v.gesture_config.smooth_wheel = false;
    v.render_rsx(&rsx! {
        <Host style={{width:Length::px(140.),height:Length::px(60.),layout:Layout::flow().column().no_wrap(),scroll_direction:ScrollDirection::Vertical}}>
            <Host style={{width:Length::px(130.),height:Length::px(50.)}}/>
            <Host on_wheel={|e: &mut WheelEvent| e.meta.prevent_default()}
                style={{width:Length::px(130.),height:Length::px(400.)}}/>
        </Host>
    })
    .unwrap();
    v.run_layout_pass();
    let root = v.node_arena().roots()[0];
    for phase in [
        WheelPhase::Began,
        WheelPhase::Momentum,
        WheelPhase::Momentum,
    ] {
        v.dispatch_platform_wheel_event(&down(40., phase));
        v.run_layout_pass();
    }
    assert_eq!(offset(&v, root), (0., 120.));
    // The next gesture starts on it.
    v.dispatch_platform_wheel_event(&down(40., WheelPhase::Began));
    assert_eq!(offset(&v, root), (0., 120.));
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
    v.gesture_config.smooth_wheel = false;
    assert!(v.dispatch_platform_wheel_event(&event));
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
    v.gesture_config.smooth_wheel = false;
    assert!(v.dispatch_platform_wheel_event(&PlatformWheelEvent {
        delta_x: 0.,
        delta_y: 1.,
        delta_mode: WheelDeltaMode::Line,
        ..wheel(WheelPhase::Changed)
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

/// A text area of `content`, 60 high, at the top of a container that scrolls.
fn text(content: &str, multiline: bool, auto_wrap: bool) -> (Viewport, NodeId, NodeId, NodeRef) {
    let mut v = Viewport::new();
    v.set_size(300, 200);
    let node = NodeRef::new();
    v.render_rsx(&rsx! {
        <Host style={{width:Length::px(160.),height:Length::px(100.),layout:Layout::flow().column().no_wrap(),scroll_direction:ScrollDirection::Vertical}}>
            <Host style={{width:Length::px(140.),height:Length::px(60.),layout:Layout::flow().column().no_wrap()}}>
                <TextArea node_ref={node.clone()} multiline={multiline} auto_wrap={auto_wrap} content={content}/>
            </Host>
            <Host style={{width:Length::px(100.),height:Length::px(400.)}}/>
        </Host>
    })
    .unwrap();
    v.run_layout_pass();
    let outer = v.node_arena().roots()[0];
    let key = v.node_arena().resolve_node_ref(&node).unwrap();
    (v, outer, key, node)
}

fn down(delta_y: f32, phase: WheelPhase) -> PlatformWheelEvent {
    PlatformWheelEvent {
        delta_x: 0.,
        delta_y,
        ..wheel(phase)
    }
}

fn run_commands(v: &mut Viewport) {
    let runtime = v.runtime.enter();
    v.run_node_commands_after_layout();
    v.run_layout_pass();
    drop(runtime);
}

#[test]
fn wheel_scrolls_text_away_from_its_caret_and_then_the_container() {
    let (mut v, outer, area, node) = text(&"line\n".repeat(20), true, true);
    v.with_ui_runtime(|| {
        node.select_range(0, 0);
        node.focus();
    });
    run_commands(&mut v);
    v.gesture_config.smooth_wheel = false;
    // Slow scrolling adds up, though text is drawn on whole pixels.
    for _ in 0..4 {
        assert!(v.dispatch_platform_wheel_event(&down(0.25, WheelPhase::Changed)));
        v.run_layout_pass();
    }
    assert_eq!(offset(&v, area), (0., 1.));
    assert!(v.dispatch_platform_wheel_event(&down(29., WheelPhase::Changed)));
    v.run_layout_pass();
    assert_eq!(offset(&v, area), (0., 30.));
    assert_eq!(offset(&v, outer), (0., 0.));

    let max = v.node_arena().scroll_extent(area).max.1;
    assert!(v.dispatch_platform_wheel_event(&down(max, WheelPhase::Changed)));
    v.run_layout_pass();
    assert_eq!(offset(&v, area), (0., max));
    assert_eq!(offset(&v, outer), (0., 30.));

    // Typing goes back to the caret.
    v.dispatch_text_input_event("x".into());
    v.run_layout_pass();
    assert_eq!(offset(&v, area), (0., 0.));
}

#[test]
fn text_with_nothing_to_scroll_leaves_the_wheel_to_its_container() {
    for (content, multiline) in [("one", true), ("one", false)] {
        let (mut v, outer, area, _) = text(content, multiline, true);
        assert!(v.dispatch_platform_wheel_event(&down(30., WheelPhase::Momentum)));
        assert_eq!(offset(&v, area), (0., 0.));
        assert_eq!(offset(&v, outer), (0., 30.));
    }
}

#[test]
fn text_scrolls_to_an_offset_and_moving_the_caret_stops_a_smooth_scroll() {
    let (mut v, _, area, node) = text(&"line\n".repeat(20), true, true);
    v.with_ui_runtime(|| node.scroll_to(0., f32::INFINITY));
    run_commands(&mut v);
    let max = v.node_arena().scroll_extent(area).max.1;
    assert!(max > 0.);
    assert_eq!(offset(&v, area), (0., max));

    let id = v.node_arena().get(area).unwrap().element.stable_id();
    let goal = |v: &Viewport| {
        v.transitions
            .scroll_transition_plugin
            .destination(id, ScrollAxis::Y)
    };
    assert!(v.dispatch_platform_wheel_event(&down(-20., WheelPhase::Changed)));
    assert_eq!(goal(&v), Some(max - 20.));
    v.with_ui_runtime(|| node.focus());
    run_commands(&mut v);
    assert_eq!(goal(&v), None);
    assert_eq!(offset(&v, area), (0., 0.));
}

#[test]
fn dragging_the_scrollbar_of_a_text_area_scrolls_and_leaves_the_focus() {
    let (mut v, _, area, _) = text(&"line\n".repeat(20), true, true);
    let max = v.node_arena().scroll_extent(area).max.1;
    let point = |v: &mut Viewport, x, y| {
        v.set_pointer_position_viewport(x, y);
        v.dispatch_pointer_move_event();
    };
    point(&mut v, 20., 8.);
    assert_eq!(v.resolve_cursor(), Cursor::Text);
    // The scrollbar comes to the mouse, which has to go on it for its cursor.
    point(&mut v, 125., 8.);
    assert_eq!(v.resolve_cursor(), Cursor::Text);
    point(&mut v, 136., 8.);
    assert_eq!(v.resolve_cursor(), Cursor::Default);

    assert!(v.dispatch_pointer_down_event(PointerButton::Left));
    point(&mut v, 90., 200.);
    v.run_layout_pass();
    assert_eq!(offset(&v, area), (0., max));
    v.dispatch_pointer_up_event(PointerButton::Left);
    assert_eq!(v.focused_node_id(), None);
    point(&mut v, 20., 8.);
    assert_eq!(v.resolve_cursor(), Cursor::Text);
    assert_eq!(offset(&v, area), (0., max));

    // The thumb comes to a press beside it.
    point(&mut v, 136., 4.);
    assert!(v.dispatch_pointer_down_event(PointerButton::Left));
    let id = v.node_arena().get(area).unwrap().element.stable_id();
    assert_eq!(
        v.transitions
            .scroll_transition_plugin
            .destination(id, ScrollAxis::Y),
        Some(0.)
    );
}

#[test]
fn text_has_the_scrollbars_its_lines_need() {
    // Without `multiline`, text still wraps into lines unless told not to.
    for (multiline, auto_wrap, down, across) in [
        (true, true, true, false),
        (true, false, true, true),
        (false, true, true, false),
        (false, false, false, false),
    ] {
        let line = "long ".repeat(200);
        let content = if multiline {
            format!("{line}\n").repeat(10)
        } else {
            line
        };
        let (v, _, area, _) = text(&content, multiline, auto_wrap);
        let arena = v.node_arena();
        let scrolled = arena
            .mutate_element_ref_with_invalidation(area, |element, _| element.scroll_by(20., 20.));
        assert_eq!(scrolled, Some(true));
        assert_eq!(offset(&v, area).1 > 0., down);
        // A single line makes a lower field.
        let bottom = if down { 56. } else { 14. };
        let element = &arena.get(area).unwrap().element;
        assert_eq!(
            (
                element.intercepts_pointer_at(136., 14.),
                element.intercepts_pointer_at(60., bottom)
            ),
            (down, across),
            "multiline {multiline}, auto_wrap {auto_wrap}"
        );
    }
}

#[test]
fn only_a_free_mouse_brings_up_a_scrollbar_by_going_to_its_edge() {
    let is_up = |v: &Viewport, key, x, y| {
        let element = &v.node_arena().get(key).unwrap().element;
        (
            element.intercepts_pointer_at(x, y),
            element.is_scrollbar_pointed_at(),
        )
    };
    let move_to = |v: &mut Viewport, pointer_type, x, y| {
        v.dispatch_platform_pointer_event(&PlatformPointerEvent {
            kind: PlatformPointerEventKind::Move { x, y },
            pointer_id: 0,
            pointer_type,
            pressure: 0.,
        });
    };
    // The bottom edge, where a child covers the container.
    let at = (60., 95.);
    let (mut v, outer, _) = nested();
    move_to(&mut v, PointerType::Touch, at.0, at.1);
    assert_eq!(is_up(&v, outer, at.0, at.1), (false, false));
    v.set_pointer_button_pressed(PointerButton::Left, true);
    move_to(&mut v, PointerType::Mouse, at.0, at.1);
    assert_eq!(is_up(&v, outer, at.0, at.1), (false, false));
    v.set_pointer_button_pressed(PointerButton::Left, false);

    // Near the edge it comes up, but what is behind keeps the pointer.
    move_to(&mut v, PointerType::Mouse, at.0, 85.);
    assert_eq!(is_up(&v, outer, at.0, 85.), (false, true));
    assert_eq!(is_up(&v, outer, at.0, at.1), (true, true));
    move_to(&mut v, PointerType::Mouse, at.0, at.1);
    assert_eq!(is_up(&v, outer, at.0, at.1), (true, true));
    // The other axis stays hidden.
    assert!(!is_up(&v, outer, 155., 40.).0);

    // A single move that ends outside lets go of it.
    move_to(&mut v, PointerType::Mouse, 280., 180.);
    assert_eq!(is_up(&v, outer, at.0, at.1), (true, false));

    // Its thumb can be dragged.
    move_to(&mut v, PointerType::Mouse, 20., at.1);
    v.set_pointer_button_pressed(PointerButton::Left, true);
    v.dispatch_pointer_down_event(PointerButton::Left);
    move_to(&mut v, PointerType::Mouse, 300., at.1);
    let max = v.node_arena().scroll_extent(outer).max.0;
    assert_eq!(offset(&v, outer), (max, 0.));
}
