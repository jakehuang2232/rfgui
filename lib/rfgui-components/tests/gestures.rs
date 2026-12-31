//! Drive real controls through the public platform entry, including cancellation.
use rfgui::{
    platform::{
        ContactId,
        ContactPhase::{self, *},
        PlatformContact, PlatformPointerButton, PointerType,
    },
    style::{Color, Layout, Length, ScrollDirection},
    time::{Duration, Instant},
    ui::{Binding, ClickEvent, RsxNode, render_root, rsx},
    view::{Element, TextArea, Viewport},
};
use rfgui_components::{
    Button, ColorWheel, Select, Slider, TreeNode, TreeView, VirtualList, VirtualRowBuilder, Window,
};
use std::{cell::Cell, rc::Rc};

#[path = "retained_controls/gpu.rs"]
mod gpu;
#[path = "gestures/performance_touch.rs"]
mod performance_touch;

fn touch(v: &mut Viewport, phase: ContactPhase, position: (f32, f32), timestamp: Instant) {
    assert!(
        v.dispatch_platform_contact(
            PlatformContact {
                id: ContactId {
                    device: 1,
                    pointer_id: 42,
                    pointer_type: PointerType::Touch
                },
                phase,
                position,
                timestamp,
                pressure: 0.6,
                button: PlatformPointerButton::Left
            }),
        "rejected {phase:?}"
    );
}

fn send(v: &mut Viewport, phase: ContactPhase, x: f32, y: f32) {
    touch(v, phase, (x, y), Instant::now());
}

fn draw(v: &mut Viewport, build: impl FnOnce() -> RsxNode) {
    let root = v.with_ui_runtime(|| render_root(build));
    v.render_rsx(&root).unwrap();
}

fn view() -> Viewport {
    let mut v = Viewport::new();
    v.set_size(360, 480);
    v.set_use_incremental_commit(true);
    let mut cfg = v.gesture_config();
    cfg.inertia = false;
    v.set_gesture_config(cfg);
    v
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

#[test]
fn repeat_button_only_activates_on_a_winning_tap() {
    let count = Rc::new(Cell::new(0));
    let form = || {
        let calls = count.clone();
        rsx! {<Element style={{width:Length::px(220.),height:Length::px(90.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
            <Button repeat on_click={move |_:&mut ClickEvent|calls.set(calls.get()+1)}>"More"</Button>
            <Element style={{height:Length::px(600.)}}/>
        </Element>}
    };
    let mut v = view();
    draw(&mut v, form);
    send(&mut v, Down, 16., 13.);
    assert_eq!(count.get(), 0);
    send(&mut v, Cancel, 16., 13.);
    draw(&mut v, form);
    assert_eq!(count.get(), 0);
    send(&mut v, Down, 16., 13.);
    send(&mut v, Up, 16., 13.);
    assert_eq!(count.get(), 1);
    draw(&mut v, form);
    send(&mut v, Down, 16., 13.);
    send(&mut v, Move, 16., -27.);
    send(&mut v, Up, 16., -27.);
    draw(&mut v, form);
    assert_eq!(count.get(), 1);
    assert_eq!(y(&v), 40.);
}

#[test]
fn virtual_list_keeps_the_scroll_host_when_original_rows_are_replaced() {
    let row: VirtualRowBuilder =
        Rc::new(|_| rsx! {<Element style={{width:Length::px(160.),height:Length::px(20.)}}/>});
    let form = || rsx! {<VirtualList item_count={10_000} height={120.} row_height={20.} render_row={row.clone()}/>};
    let mut v = view();
    draw(&mut v, form);
    send(&mut v, Down, 40., 90.);
    for i in 1..=5 {
        send(&mut v, Move, 40., 90. - i as f32 * 80.);
        draw(&mut v, form);
        assert_eq!(y(&v), i as f32 * 80.);
        assert_eq!(v.active_contact_count(), 1);
    }
    send(&mut v, Up, 40., -310.);
    assert_eq!(v.active_contact_count(), 0);
}

#[test]
fn horizontal_slider_drag_and_editor_capture_precede_parent_pan() {
    let value = Binding::new(12.);
    let form = || {
        rsx! {
            <Element style={{width:Length::px(250.),height:Length::px(130.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
                <Slider binding={value.clone()}/>
                <TextArea content="abcdefghi" style={{width:Length::px(240.),height:Length::px(70.)}}/>
                <Element style={{height:Length::px(500.)}}/>
            </Element>
        }
    };
    let mut v = view();
    draw(&mut v, form);
    for start in [12., 28.] {
        send(&mut v, Down, 15., start);
        if start == 12. {
            assert!(v.pointer_capture_node_id().is_none());
            assert_eq!(value.get_committed(), 12.);
        } else {
            assert!(v.pointer_capture_node_id().is_some());
        }
        draw(&mut v, form);
        send(&mut v, Move, 195., start - 50.);
        send(&mut v, Cancel, 195., start - 50.);
        draw(&mut v, form);
        assert_eq!(y(&v), 0.);
        assert!(v.pointer_capture_node_id().is_none());
        assert!(
            value.get_committed() > 50.,
            "value={} start={start}",
            value.get_committed()
        );
    }
    assert!(
        v.semantic_tree()
            .nodes()
            .iter()
            .any(|n| n.editor.is_some() && n.focused)
    );
}

#[test]
fn virtual_tree_scroll_does_not_select_a_row() {
    let selected = Binding::new(None::<String>);
    let form = || {
        rsx! {<TreeView::<String> virtual_height={130.} selected_binding={selected.clone()}
        nodes={(0..100).map(|i|TreeNode::leaf(i.to_string(),format!("Row {i}"))).collect::<Vec<_>>()}/>}
    };
    let mut v = view();
    draw(&mut v, form);
    let first_label = |v: &Viewport| {
        v.semantic_tree()
            .nodes()
            .iter()
            .filter_map(|n| n.properties.label.clone())
            .find(|s| s.starts_with("Row "))
            .unwrap()
    };
    let first = first_label(&v);
    send(&mut v, Down, 65., 70.);
    send(&mut v, Move, 65., -300.);
    send(&mut v, Up, 65., -300.);
    draw(&mut v, form);
    assert_ne!(first_label(&v), first);
    assert!(selected.get_committed().is_none());
}

#[test]
fn select_popup_consumes_touch_scroll_without_committing_an_option() {
    let selected = Binding::new("Option 0".to_owned());
    let form = || {
        rsx! {
            <Element style={{width:Length::px(260.),height:Length::px(460.)}}>
                <Select::<String,String> value={selected.clone()}
                    data={(0..40).map(|i|format!("Option {i}")).collect::<Vec<_>>()}
                    to_label={(|s:&String,_:usize|s.clone()) as fn(&String,usize)->String}/>
            </Element>
        }
    };
    let mut v = view();
    draw(&mut v, form);
    send(&mut v, Down, 20., 15.);
    send(&mut v, Up, 20., 15.);
    draw(&mut v, form);
    let trigger = v.focused_node_id().unwrap();
    let menu = v.node_arena().children_of(trigger)[1];
    send(&mut v, Down, 40., 110.);
    send(&mut v, Move, 40., 60.);
    send(&mut v, Up, 40., 60.);
    draw(&mut v, form);
    assert!(
        v.node_arena()
            .get(menu)
            .unwrap()
            .element
            .get_scroll_offset()
            .1
            > 0.
    );
    assert_eq!(selected.get_committed(), "Option 0");
}

#[test]
fn cancelled_title_drag_stops_moving_the_window() {
    let calls = Rc::new(Cell::new(0));
    let form = || {
        let count = calls.clone();
        rsx! {<Window title="Touch" width={280.} height={210.}
        on_move={rfgui_components::on_move(move |_,_|count.set(count.get()+1))}/>}
    };
    let mut v = view();
    draw(&mut v, form);
    send(&mut v, Down, 50., 16.);
    assert!(v.pointer_capture_node_id().is_some());
    draw(&mut v, form);
    send(&mut v, Move, 80., 36.);
    assert!(calls.get() > 0);
    send(&mut v, Cancel, 80., 36.);
    draw(&mut v, form);
    let before = calls.get();
    send(&mut v, Down, 120., 120.);
    send(&mut v, Move, 160., 140.);
    send(&mut v, Up, 160., 140.);
    assert_eq!(calls.get(), before);
}

#[test]
fn hold_repeats_until_cancel_or_lift_without_an_extra_click() {
    let clicks = Rc::new(Cell::new(0));
    let form = || {
        let count = clicks.clone();
        rsx! {<Element style={{width:Length::px(200.),height:Length::px(90.)}}>
            <Button repeat on_click={move |_:&mut ClickEvent| count.set(count.get()+1)}>"More"</Button>
        </Element>}
    };
    let mut v = view();
    let mut clock = Instant::now() + Duration::from_secs(1);
    let mut advance = |v: &Viewport| {
        for _ in 0..20 {
            clock += Duration::from_millis(25);
            v.with_ui_runtime(|| rfgui::ui::run_due_timers(clock));
        }
    };
    draw(&mut v, form);
    for phase in [Cancel, Up] {
        let before = clicks.get();
        send(&mut v, Down, 16., 12.);
        draw(&mut v, form);
        advance(&v);
        let after = clicks.get();
        assert!(after > before);
        send(&mut v, phase, 16., 12.);
        draw(&mut v, form);
        advance(&v);
        assert_eq!(clicks.get(), after);
    }
}

#[test]
fn pointer_focus_keeps_virtual_active_row_without_revealing_it() {
    let row: VirtualRowBuilder = Rc::new(|_| rsx! {<Element style={{height:Length::px(20.)}}/>});
    let form = || rsx! {<VirtualList item_count={100} height={100.} row_height={20.} overscan={4} render_row={row.clone()}/>};
    let mut v = view();
    draw(&mut v, form);
    send(&mut v, Down, 30., 70.);
    send(&mut v, Move, 30., 30.);
    send(&mut v, Up, 30., 30.);
    draw(&mut v, form);
    for restore in [false, true] {
        if restore {
            v.set_host_focus(false);
            draw(&mut v, form);
            v.set_host_focus(true);
            draw(&mut v, form);
        }
        let tree = v.semantic_tree();
        assert!(
            tree.get(tree.focused().unwrap())
                .unwrap()
                .active_descendant
                .is_some()
        );
        assert_eq!(y(&v), 40.);
    }
}

#[test]
fn vertical_swipe_on_slider_keeps_value_and_moves_page() {
    let value = Binding::new(42.);
    let mut v = view();
    draw(&mut v, || {
        rsx! {
        <Element style={{width:Length::px(260.),height:Length::px(120.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
            <Slider binding={value.clone()}/>
            <Element style={{height:Length::px(500.)}}/>
        </Element>}
    });
    send(&mut v, Down, 70., 10.);
    send(&mut v, Move, 71., -40.);
    send(&mut v, Up, 71., -40.);
    assert_eq!(value.get_committed(), 42.);
    assert_eq!(y(&v), 50.);
}

#[test]
fn a_finger_on_a_color_wheel_does_not_scroll_what_is_around_it() {
    let color = Binding::new(Color::rgb(255, 0, 0));
    let form = || {
        rsx! {
            <Element style={{
                width: Length::px(220.),
                height: Length::px(210.),
                layout: Layout::flow().column(),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                <ColorWheel binding={color.clone()} />
                <Element style={{ height: Length::px(500.) }} />
            </Element>
        }
    };
    let mut v = view();
    draw(&mut v, form);
    // From the right of the ring down to its bottom, and past it.
    send(&mut v, Down, 188., 100.);
    for (x, y) in [(186., 130.), (150., 180.), (100., 195.)] {
        send(&mut v, Move, x, y);
        draw(&mut v, form);
    }
    send(&mut v, Up, 100., 195.);
    draw(&mut v, form);
    assert_eq!(y(&v), 0.);
    assert_eq!(color.get_committed(), Color::rgb(0, 255, 255));
    // In the ring but off the triangle there is nothing to drag.
    send(&mut v, Down, 100., 40.);
    send(&mut v, Move, 100., 10.);
    draw(&mut v, form);
    send(&mut v, Up, 100., 10.);
    draw(&mut v, form);
    assert!(y(&v) > 0.);
    assert_eq!(color.get_committed(), Color::rgb(0, 255, 255));
}
