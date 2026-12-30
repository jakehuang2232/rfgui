//! A value that goes back before its transition is over returns from where it
//! is drawn: it does not go on to the end it was given first.

use super::super::Viewport;
use super::common::run_layout_for_test;
use crate::style::{
    BorderRadius, Color, Length, Opacity, Padding, Position, Transform, Transition,
    TransitionProperty, Translate,
};
use crate::time::Instant;
use crate::transition::{StyleField, StyleValue};
use crate::ui::{RsxNode, rsx};
use crate::view::base_component::{Element, Text};
use crate::view::{Element as HostElement, Text as HostText};
use std::time::Duration;

/// What `drawn` lists. All go from 0 to 100 here.
const VALUES: [&str; 10] = [
    "opacity",
    "background",
    "radius",
    "padding",
    "transform",
    "width",
    "height",
    "left",
    "text color",
    "text opacity",
];

fn scene(amount: f32, delay: u32) -> RsxNode {
    let color = Color::rgb(amount as u8, 0, 0);
    let transitions = |properties: &[TransitionProperty]| {
        let transition = |&property| Transition::new(property, 400).linear().delay(delay);
        properties.iter().map(transition).collect::<Vec<_>>()
    };
    rsx! {
        <HostElement style={{ width: Length::px(400.0), height: Length::px(300.0) }}>
            <HostElement style={{
                position: Position::absolute().left(Length::px(amount)).top(Length::Zero),
                width: Length::px(100.0 + amount),
                height: Length::px(100.0 + amount),
                opacity: Opacity::new(amount / 100.0),
                background: color,
                border_radius: BorderRadius::uniform(Length::px(amount / 10.0)),
                transform: Transform::new([Translate::x(Length::px(amount))]),
                padding: Padding::new().left(Length::px(amount)),
                transition: transitions(&[TransitionProperty::All, TransitionProperty::Position]),
            }}>
                <HostText style={{
                    color: color,
                    opacity: Opacity::new(amount / 100.0),
                    transition: transitions(&[
                        TransitionProperty::Color,
                        TransitionProperty::Opacity,
                    ]),
                }}>"text"</HostText>
            </HostElement>
        </HostElement>
    }
}

fn drawn(viewport: &Viewport) -> [f32; 10] {
    let arena = &viewport.scene.node_arena;
    let key = arena.children_of(viewport.scene.ui_root_keys[0])[0];
    let node = arena.get(key).expect("box");
    let element = node.element.as_any().downcast_ref::<Element>();
    let element = element.expect("element");
    let red = |field| match element.drawn_style_value(field) {
        StyleValue::Color(color) => f32::from(color.to_rgba_u8()[0]),
        other => panic!("a color, not {other:?}"),
    };
    let StyleValue::Scalar(opacity) = element.drawn_style_value(StyleField::Opacity) else {
        panic!("a number");
    };
    let text_key = arena.children_of(key)[0];
    let text_node = arena.get(text_key).expect("text");
    let text = text_node.element.as_any().downcast_ref::<Text>();
    let text = text.expect("text");
    let placed = node.element.box_model_snapshot();
    [
        opacity * 100.0,
        red(StyleField::BackgroundColor),
        element.drawn_border_radii()[0] * 10.0,
        text_node.element.box_model_snapshot().x - placed.x,
        -element.point_before_transform(0.0, 0.0).expect("a point").0,
        placed.width - 100.0,
        placed.height - 100.0,
        placed.x,
        f32::from(text.drawn_color().to_rgba_u8()[0]),
        text.drawn_opacity() * 100.0,
    ]
}

/// Draws one frame, `now` seconds after `start`.
fn frame(viewport: &mut Viewport, amount: f32, delay: u32, start: Instant, now: f64) -> [f32; 10] {
    let at = start + Duration::from_secs_f64(now);
    viewport
        .render_rsx_at(&scene(amount, delay), at, None)
        .expect("render");
    run_layout_for_test(viewport, 400.0, 300.0);
    viewport.run_post_layout_transitions(0.05, now);
    viewport.run_relayout_pass();
    drawn(viewport)
}

#[test]
fn a_value_that_goes_back_returns_from_where_it_is_drawn() {
    // How long the value was 100, and the delay of the transition.
    for (frames, delay) in [(1, 0), (4, 0), (3, 400)] {
        let mut viewport = Viewport::without_frames_for_test();
        viewport.set_size(400, 300);
        let start = Instant::now();
        let mut now = 0.0;
        assert_eq!(frame(&mut viewport, 0.0, delay, start, 0.0), [0.0; 10]);
        let mut last = [0.0; 10];
        for _ in 0..frames {
            now += 0.05;
            last = frame(&mut viewport, 100.0, delay, start, now);
        }
        for step in 0..30 {
            let next = frame(&mut viewport, 0.0, delay, start, now);
            now += 0.05;
            for ((name, next), last) in VALUES.iter().zip(next).zip(last) {
                assert!(
                    // Sizes are drawn in whole pixels.
                    (-0.01..=last + 1.0).contains(&next),
                    "{name} went from {last} to {next}, {step} frames after {frames} with a delay of {delay}"
                );
            }
            last = next;
        }
        assert_eq!(last, [0.0; 10], "{frames} frames, delay {delay}");
    }
}
