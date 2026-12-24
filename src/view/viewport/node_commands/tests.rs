use super::*;
use crate::style::{Layout, Length, ScrollDirection};
use crate::ui::{NodeRef, PointerDownEvent, rsx};
use crate::view::{Element as Host, TextArea as Editor};
use std::cell::Cell;
use std::rc::Rc;

fn mount(tree: RsxNode) -> Viewport {
    let mut view = Viewport::new();
    view.set_size(240, 200);
    view.set_use_incremental_commit(true);
    update(&mut view, tree);
    view
}

/// Commits `tree` and does what a frame does up to its layout.
fn update(view: &mut Viewport, tree: RsxNode) {
    view.render_rsx(&tree).unwrap();
    after_layout(view);
}

fn after_layout(view: &mut Viewport) {
    let runtime = view.runtime.enter();
    view.run_layout_pass();
    view.run_node_commands_after_layout();
    drop(runtime);
}

fn press(view: &mut Viewport) {
    view.set_pointer_position_viewport(5., 5.);
    view.set_pointer_button_pressed(PointerButton::Left, true);
    view.dispatch_pointer_down_event(PointerButton::Left);
    view.set_pointer_button_pressed(PointerButton::Left, false);
}

fn offset(view: &Viewport, node: &NodeRef) -> f32 {
    let key = view.node_arena().resolve_node_ref(node).unwrap();
    view.node_arena().scroll_extent(key).offset.1
}

fn row(height: f32) -> RsxNode {
    rsx! { <Host style={{width: Length::px(100.), height: Length::px(height)}}/> }
}

/// A 100 high list of rows that are 40 high, below a 20 high button.
fn list(
    rows: usize,
    list: &NodeRef,
    target: Option<(usize, &NodeRef)>,
    on_press: impl FnMut(&mut PointerDownEvent) + 'static,
) -> RsxNode {
    let rows: Vec<RsxNode> = (0..rows)
        .map(|index| match target {
            Some((at, node)) if at == index => rsx! {
                <Host node_ref={node.clone()} style={{width: Length::px(100.), height: Length::px(40.)}}/>
            },
            _ => row(40.),
        })
        .collect();
    rsx! {
        <Host style={{width: Length::px(200.), layout: Layout::flow().column().no_wrap()}}>
            <Host on_pointer_down={on_press}
                style={{width: Length::px(100.), height: Length::px(20.)}}/>
            <Host node_ref={list.clone()} style={{
                width: Length::px(120.),
                height: Length::px(100.),
                layout: Layout::flow().column().no_wrap(),
                scroll_direction: ScrollDirection::Vertical,
            }}>{rows}</Host>
        </Host>
    }
}

#[test]
fn scrolling_to_the_end_reaches_content_added_by_the_same_handler() {
    let node = NodeRef::new();
    let end = node.clone();
    let press_end = move |_: &mut PointerDownEvent| end.scroll_to(0., f32::INFINITY);
    let mut view = mount(list(5, &node, None, press_end.clone()));
    press(&mut view);
    assert_eq!(offset(&view, &node), 0., "waits for the layout");
    update(&mut view, list(10, &node, None, press_end));
    assert_eq!(offset(&view, &node), 300.);
}

#[test]
fn scroll_commands_stay_inside_the_content_and_run_in_order() {
    let node = NodeRef::new();
    let list_ref = node.clone();
    let mut view = mount(list(5, &node, None, move |_| {
        list_ref.scroll_to(50., 30.);
        list_ref.scroll_by(0., 25.);
        list_ref.scroll_to(0., f32::NAN);
    }));
    press(&mut view);
    after_layout(&mut view);
    assert_eq!(offset(&view, &node), 55.);
    let key = view.node_arena().resolve_node_ref(&node).unwrap();
    assert_eq!(view.node_arena().scroll_extent(key).offset.0, 0.);
}

#[test]
fn a_node_is_aligned_in_its_container() {
    for (block, expected) in [
        (ScrollAlignment::Nearest, 140.),
        (ScrollAlignment::Start, 200.),
        (ScrollAlignment::Center, 170.),
        (ScrollAlignment::End, 140.),
    ] {
        let (node, target) = (NodeRef::new(), NodeRef::new());
        let row = target.clone();
        let mut view = mount(list(12, &node, Some((5, &target)), move |_| {
            row.scroll_into_view(ScrollIntoViewOptions {
                block,
                ..Default::default()
            })
        }));
        press(&mut view);
        after_layout(&mut view);
        assert_eq!(offset(&view, &node), expected, "{block:?}");
    }
}

#[test]
fn a_smooth_scroll_is_animated_and_a_plain_one_stops_it() {
    let (node, target) = (NodeRef::new(), NodeRef::new());
    let (row, top) = (target.clone(), node.clone());
    let smooth = Rc::new(Cell::new(true));
    let is_smooth = smooth.clone();
    let mut view = mount(list(12, &node, Some((5, &target)), move |_| {
        if is_smooth.get() {
            row.scroll_into_view(ScrollIntoViewOptions {
                smooth: true,
                ..Default::default()
            });
        } else {
            top.scroll_to(0., 0.);
        }
    }));
    let key = view.node_arena().resolve_node_ref(&node).unwrap();
    let id = view.node_arena().get(key).unwrap().element.stable_id();
    let destination = |view: &Viewport| {
        view.transitions
            .scroll_transition_plugin
            .destination(id, ScrollAxis::Y)
    };
    press(&mut view);
    after_layout(&mut view);
    assert_eq!(offset(&view, &node), 0.);
    assert_eq!(destination(&view), Some(140.));
    smooth.set(false);
    press(&mut view);
    after_layout(&mut view);
    assert_eq!(offset(&view, &node), 0.);
    assert_eq!(destination(&view), None);
}

#[test]
fn a_handler_reads_the_scroll_position_of_its_own_node() {
    let seen = Rc::new(Cell::new(None));
    let log = seen.clone();
    let node = NodeRef::new();
    let mut view = mount(rsx! {
        <Host node_ref={node.clone()}
            on_pointer_down={move |event: &mut PointerDownEvent| {
                let own = event.meta.current_target();
                log.set(Some((own.scroll_offset(), own.max_scroll_offset())));
            }}
            style={{
                width: Length::px(120.),
                height: Length::px(100.),
                layout: Layout::flow().column().no_wrap(),
                scroll_direction: ScrollDirection::Vertical,
            }}>{row(260.)}</Host>
    });
    let runtime = view.runtime.enter();
    node.scroll_to(0., 45.);
    drop(runtime);
    after_layout(&mut view);
    press(&mut view);
    assert_eq!(seen.get(), Some(((0., 45.), (0., 160.))));
}

#[test]
fn a_node_shown_by_the_handler_can_be_focused_and_selected_at_once() {
    let field = NodeRef::new();
    let scene = |shown: bool| {
        let show = field.clone();
        let field = shown.then(|| {
            rsx! { <Editor node_ref={field.clone()} content={"abcdef"}
            style={{width: Length::px(100.), height: Length::px(30.)}}/> }
        });
        rsx! {
            <Host style={{width: Length::px(200.), layout: Layout::flow().column().no_wrap()}}>
                <Host on_pointer_down={move |_: &mut PointerDownEvent| {
                        show.focus();
                        show.select_range(1, 4);
                    }}
                    style={{width: Length::px(100.), height: Length::px(20.)}}/>
                {field}
            </Host>
        }
    };
    let mut view = mount(scene(false));
    press(&mut view);
    assert_eq!(view.focused_node_id(), None);
    update(&mut view, scene(true));
    let key = view.node_arena().resolve_node_ref(&field).unwrap();
    assert_eq!(view.focused_node_id(), Some(key));
    let node = view.node_arena().get(key).unwrap();
    let area = node.element.as_any().downcast_ref::<TextArea>().unwrap();
    assert_eq!(
        (area.selection_anchor_char, area.selection_focus_char),
        (Some(1), Some(4))
    );
}

#[test]
fn a_command_for_a_missing_node_is_given_up_after_one_layout() {
    let missing = NodeRef::new();
    let wanted = missing.clone();
    let node = NodeRef::new();
    let mut view = mount(list(5, &node, None, move |_| {
        wanted.focus();
        wanted.scroll_to(0., 10.);
    }));
    press(&mut view);
    let pending = |view: &Viewport| view.with_ui_runtime(crate::ui::has_queued_commands);
    assert!(pending(&view));
    after_layout(&mut view);
    assert!(!pending(&view));
}

#[test]
fn a_timer_can_ask_for_a_frame_to_scroll() {
    let node = NodeRef::new();
    let mut view = mount(list(5, &node, None, |_| {}));
    let wakes = Rc::new(Cell::new(0));
    let count = wakes.clone();
    view.with_ui_runtime(|| {
        crate::ui::set_redraw_callback(move || count.set(count.get() + 1));
        node.scroll_to(0., 20.);
    });
    assert_eq!(wakes.get(), 1);
    after_layout(&mut view);
    assert_eq!(offset(&view, &node), 20.);
}

#[test]
fn a_handler_reads_another_node_through_its_ref() {
    let (node, absent) = (NodeRef::new(), NodeRef::new());
    let seen = Rc::new(Cell::new(None));
    let (log, list_ref) = (seen.clone(), node.clone());
    let mut view = mount(list(5, &node, None, move |event| {
        assert!(event.meta.node(&absent).is_none());
        let list = event.meta.node(&list_ref).unwrap();
        log.set(Some((list.scroll_offset(), list.max_scroll_offset())));
    }));
    view.with_ui_runtime(|| node.scroll_to(0., 45.));
    after_layout(&mut view);
    press(&mut view);
    assert_eq!(seen.get(), Some(((0., 45.), (0., 100.))));
}
