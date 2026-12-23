use super::super::*;
use crate::style::{ParsedValue, PropertyId, Transition, Transitions, Translate};

fn style(background: Color, x: f32) -> Style {
    let mut style = Style::new();
    style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::Color(background.into()),
    );
    style.set_transform(Transform::new([Translate::x(Length::px(x))]));
    style.insert(
        PropertyId::Transition,
        ParsedValue::Transition(Transitions::from(vec![Transition::new(
            TransitionProperty::All,
            100,
        )])),
    );
    style
}

/// A style that changes during a transition starts the next one from what
/// is drawn, and reaching the computed values keeps no copy of them.
#[test]
fn a_change_during_a_transition_starts_from_the_drawn_values() {
    let half = Color::rgb(50, 50, 50);
    let half_way = Transform::new([Translate::x(Length::px(20.0))]);
    let mut element = Element::new(0.0, 0.0, 10.0, 10.0);
    element.replace_style(style(Color::rgb(0, 0, 0), 0.0));
    element.replace_style(style(Color::rgb(100, 100, 100), 40.0));
    element.take_style_transition_requests();
    element.set_background_color_value(half);
    element.set_transform_value(half_way.clone());

    element.replace_style(style(Color::rgb(200, 0, 0), 80.0));
    let requests = element.take_style_transition_requests();
    let from = |field| {
        let request = requests.iter().find(|request| request.field == field);
        &request.expect("a transition").from
    };
    assert_eq!(*from(StyleField::BackgroundColor), StyleValue::Color(half));
    assert_eq!(
        *from(StyleField::Transform),
        StyleValue::Transform(half_way)
    );

    element.set_background_color_value(Color::rgb(200, 0, 0));
    element.set_transform_value(Transform::new([Translate::x(Length::px(80.0))]));
    assert!(element.drawn_overrides.colors.is_none());
    assert!(element.drawn_overrides.transform.is_none());
}
