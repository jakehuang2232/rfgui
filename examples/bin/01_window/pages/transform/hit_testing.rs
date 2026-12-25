use crate::doc::{Container, Example};
use crate::rfgui::style::{
    Align, Angle, BorderRadius, Cursor, JustifyContent, Layout, Length, Origin, Perspective,
    Position, Rotate, Transform,
};
use crate::rfgui::ui::{PointerMoveEvent, RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

/// A tilted card with a dot where it says the pointer is.
#[component]
pub fn HitTesting() -> RsxNode {
    let (theme, _) = use_theme();
    let pointer = use_state(|| None::<(f32, f32)>);
    let (follow, leave) = (pointer.clone(), pointer.clone());
    let says = match pointer.get() {
        Some((x, y)) => format!("The pointer is at {x:.0}, {y:.0}"),
        None => String::from("The pointer is not over the card"),
    };
    let dot = pointer.get().map(|(x, y)| {
        rsx! {
            <Element style={{
                position: Position::absolute()
                    .left(Length::px(x))
                    .top(Length::px(y))
                    .origin(Origin::center()),
                width: Length::px(14.0),
                height: Length::px(14.0),
                background: theme.color.warning.base.clone(),
                border_radius: BorderRadius::uniform(Length::px(7.0)),
            }} />
        }
    });
    rsx! {
        <Example>
            <Container layout={Layout::flow().row()}>
                <Element style={{
                    width: Length::percent(100.0),
                    height: Length::px(230.0),
                    layout: Layout::flex()
                        .row()
                        .justify_content(JustifyContent::Center)
                        .align(Align::Center),
                }}>
                    <Element
                        style={{
                            width: Length::px(240.0),
                            height: Length::px(140.0),
                            background: theme.color.primary.base.clone(),
                            border_radius: theme.radius.md,
                            cursor: Cursor::Crosshair,
                            transform: Transform::new([
                                Perspective::px(600.0),
                                Rotate::x(Angle::deg(30.0)).y(Angle::deg(30.0)).z(Angle::deg(-12.0)),
                            ]),
                        }}
                        on_pointer_move={move |event: &mut PointerMoveEvent| {
                            follow.set(Some((event.pointer.local_x, event.pointer.local_y)));
                        }}
                        on_pointer_leave={move |_| leave.set(None)}
                    >
                        {dot}
                    </Element>
                </Element>
            </Container>
            <Text>{says}</Text>
        </Example>
    }
}
