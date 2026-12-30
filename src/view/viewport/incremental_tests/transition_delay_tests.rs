//! While a transition waits out its delay, what is drawn stays at the start,
//! though the style already holds the end.

use super::super::Viewport;
use super::common::run_layout_for_test;
use crate::style::{
    Border, BorderRadius, BoxShadow, Color, Length, Opacity, Padding, Transform, Transition,
    TransitionProperty, Translate,
};
use crate::transition::{StyleField, StyleValue};
use crate::ui::{RsxNode, rsx};
use crate::view::base_component::{DirtyFlags, Element, Text};
use crate::view::node_arena::NodeKey;
use crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty;
use crate::view::{Element as HostElement, Text as HostText};

const FIELDS: [StyleField; 8] = [
    StyleField::Opacity,
    StyleField::BorderRadius,
    StyleField::BackgroundColor,
    StyleField::Color,
    StyleField::BorderTopColor,
    StyleField::BoxShadow,
    StyleField::Transform,
    StyleField::PaddingLeft,
];

/// A box changing everything it can, with one Text that inherits its color
/// and one with a color and a transition of its own.
fn scene(toggled: bool) -> RsxNode {
    let amount = if toggled { 20.0 } else { 10.0 };
    let color = Color::rgb(if toggled { 200 } else { 0 }, 0, 0);
    let delayed = |property| [Transition::new(property, 400).linear().delay(400)];
    rsx! {
        <HostElement style={{
            width: Length::px(100.0),
            height: Length::px(100.0),
            opacity: Opacity::new(if toggled { 1.0 } else { 0.0 }),
            border_radius: Length::px(amount),
            background: color,
            color: color,
            border: Border::uniform(Length::px(1.0), &color),
            box_shadow: vec![BoxShadow::new().color(color).offset_x(amount)],
            transform: Transform::new([Translate::x(Length::px(amount))]),
            padding: Padding::new().left(Length::px(amount)),
            transition: delayed(TransitionProperty::All),
        }}>
            <HostText>"inherits"</HostText>
            <HostText style={{
                color: color,
                transition: delayed(TransitionProperty::Color),
            }}>"its own"</HostText>
        </HostElement>
    }
}

fn render(viewport: &mut Viewport, toggled: bool) {
    viewport.render_rsx(&scene(toggled)).expect("render");
    run_layout_for_test(viewport, 400.0, 300.0);
}

fn transition(viewport: &mut Viewport, now: f64) {
    // The last word on what is drawn is that of a layout after the samples.
    viewport.run_post_layout_transitions(0.016, now);
    viewport.run_relayout_pass();
}

/// Which of `FIELDS` draw the values `start` lists.
fn at_start(viewport: &Viewport, start: &[StyleValue]) -> Vec<bool> {
    let node = viewport
        .scene
        .node_arena
        .get(viewport.scene.ui_root_keys[0]);
    let node = node.expect("box");
    let element = node.element.as_any().downcast_ref::<Element>();
    let element = element.expect("element");
    let fields = FIELDS.into_iter().zip(start);
    fields
        .map(|(field, value)| element.draws_style_value(field, value))
        .collect()
}

fn text_colors(viewport: &Viewport) -> [u8; 2] {
    let arena = &viewport.scene.node_arena;
    let texts: [NodeKey; 2] = arena
        .children_of(viewport.scene.ui_root_keys[0])
        .try_into()
        .expect("two texts");
    texts.map(|key| {
        let node = arena.get(key).expect("text");
        let text = node.element.as_any().downcast_ref::<Text>().expect("text");
        text.drawn_color().to_rgba_u8()[0]
    })
}

#[test]
fn a_delayed_transition_draws_its_start_until_it_begins() {
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_size(400, 300);
    render(&mut viewport, false);
    transition(&mut viewport, 1.0);
    let start = {
        let arena = &viewport.scene.node_arena;
        let node = arena.get(viewport.scene.ui_root_keys[0]).expect("box");
        let element = node.element.as_any().downcast_ref::<Element>();
        let element = element.expect("element");
        FIELDS.map(|field| element.computed_style_value(field))
    };
    assert_eq!(at_start(&viewport, &start), [true; 8]);

    // Also when the scene renders again meanwhile.
    for now in [1.016, 1.2, 1.35] {
        render(&mut viewport, true);
        transition(&mut viewport, now);
        assert_eq!(at_start(&viewport, &start), [true; 8], "at {now}");
        assert_eq!(text_colors(&viewport), [0, 0], "at {now}");
    }

    render(&mut viewport, true);
    transition(&mut viewport, 1.6);
    assert_eq!(at_start(&viewport, &start), [false; 8]);
    assert!(
        text_colors(&viewport)
            .iter()
            .all(|&red| red > 0 && red < 200)
    );
}

#[test]
fn waiting_out_a_delay_repaints_nothing() {
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_size(400, 300);
    render(&mut viewport, false);
    transition(&mut viewport, 1.0);
    render(&mut viewport, true);
    transition(&mut viewport, 1.016);
    let root = viewport.scene.ui_root_keys[0];
    let arena = &mut viewport.scene.node_arena;
    assert!(clear_subtree_dirty_flags_with_arena_dirty(
        arena,
        root,
        DirtyFlags::ALL
    ));
    transition(&mut viewport, 1.2);
    let arena = &viewport.scene.node_arena;
    for key in std::iter::once(root).chain(arena.children_of(root)) {
        let flags = arena.get(key).expect("node").element.local_dirty_flags();
        assert_eq!(flags, DirtyFlags::NONE);
    }
}

/// Each corner goes its own way, also to an end without any radius.
#[test]
fn corners_fade_one_by_one() {
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_size(400, 300);
    let mut show = |radii: BorderRadius, now| {
        let scene = rsx! {
            <HostElement style={{
                width: Length::px(100.0),
                height: Length::px(100.0),
                border_radius: radii,
                transition: [Transition::new(TransitionProperty::BorderRadius, 400).linear()],
            }} />
        };
        viewport.render_rsx(&scene).expect("render");
        run_layout_for_test(&mut viewport, 400.0, 300.0);
        transition(&mut viewport, now);
        let arena = &viewport.scene.node_arena;
        let node = arena.get(viewport.scene.ui_root_keys[0]).expect("box");
        let element = node.element.as_any().downcast_ref::<Element>();
        let radii = element.expect("element").drawn_border_radii();
        radii.map(|radius| radius.round() as i32)
    };
    let none = BorderRadius::new();
    let one = none.top_left(Length::px(20.0));
    assert_eq!(show(one, 1.0), [20, 0, 0, 0]);
    let _ = show(none, 1.0);
    assert_eq!(show(none, 1.2), [10, 0, 0, 0]);
    assert_eq!(show(none, 1.5), [0; 4]);

    let other = none.bottom_right(Length::px(40.0));
    let _ = show(one, 2.0);
    assert_eq!(show(one, 2.5), [20, 0, 0, 0]);
    let _ = show(other, 3.0);
    assert_eq!(show(other, 3.2), [10, 0, 20, 0]);
}
