use super::Element;
use super::menu::{MenuLook, corner};
use crate::style::{Border, BorderRadius, ClipMode, Color, Layout, Length, Position};
use crate::ui::{RsxNode, component, rsx, use_platform, use_viewport};

const SIZE: f32 = 28.;
const DOT: f32 = 4.;
/// Of the box an arrow is two sides of.
const ARROW: f32 = 5.;
/// From the middle of the mark to that of an arrow's box.
const ARROW_DISTANCE: f32 = 7.;

/// The place after the roots of the app where the mark shows that the middle
/// button scrolls from. It is there all the time, so that showing the mark
/// leaves the other roots alone.
#[component]
pub(crate) fn AutoscrollSlot() -> RsxNode {
    let Some(mark) = use_viewport().autoscroll() else {
        return RsxNode::fragment(vec![]);
    };
    let look = MenuLook::of(use_platform().theme);
    let (x, y) = mark.position;
    let [across, down] = mark.axes;
    // The angle that turns the corner of a box towards each side.
    let arrows = [
        (across, 135., -1., 0.),
        (across, -45., 1., 0.),
        (down, -135., 0., -1.),
        (down, 45., 0., 1.),
    ];
    let arrows = arrows
        .into_iter()
        .filter(|&(shown, ..)| shown)
        .map(|(_, angle, dx, dy)| {
            let arrow = corner((ARROW, ARROW), angle, 0., look.text);
            centered(ARROW, (dx * ARROW_DISTANCE, dy * ARROW_DISTANCE), arrow)
        })
        .collect::<Vec<_>>();
    rsx! {
        <Element style={{
            position: Position::absolute()
                .left(Length::px(x - SIZE / 2.))
                .top(Length::px(y - SIZE / 2.))
                .clip(ClipMode::Viewport),
            width: Length::px(SIZE),
            height: Length::px(SIZE),
            background: look.background,
            border: Border::uniform(Length::px(1.), &look.border),
            border_radius: BorderRadius::uniform(Length::px(SIZE / 2.)),
            box_shadow: vec![look.shadow],
        }}>
            {centered(DOT, (0., 0.), dot(look.text))}
            {arrows}
        </Element>
    }
}

fn dot(color: Color) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::px(DOT),
            height: Length::px(DOT),
            background: color,
            border_radius: BorderRadius::uniform(Length::px(DOT / 2.)),
        }}/>
    }
}

/// `child`, a square of `size`, at a distance from the middle of the mark.
fn centered(size: f32, (dx, dy): (f32, f32), child: RsxNode) -> RsxNode {
    // Inside the border.
    let start = (SIZE - size) / 2. - 1.;
    rsx! {
        <Element style={{
            position: Position::absolute()
                .left(Length::px(start + dx))
                .top(Length::px(start + dy)),
            width: Length::px(size),
            height: Length::px(size),
            layout: Layout::flow().column(),
        }}>
            {child}
        </Element>
    }
}
