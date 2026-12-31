# Style values

Everything here is in `rfgui::style`. A value in `style={{ ... }}` is any Rust expression of the right type, including `if`. All style properties are in the struct `ElementStylePropSchema` in `src/view/tags.rs`, and those of `Text` in `TextStylePropSchema`.

```rust
use rfgui::style::*;
use rfgui::ui::{RsxNode, component, rsx};
use rfgui::view::{Element, Text};

#[component]
fn EveryKindOfValue() -> RsxNode {
    let gray = Color::rgb(200, 200, 200);
    rsx! {
        <Element style={{
            // Lengths: px, percent, vw, vh, Zero and calc. The operators need
            // `Operator` and are plus, subtract, multiply and divide.
            width: Length::px(320.0),
            max_width: Length::percent(100.0),
            min_height: Length::vh(50.0),
            height: Length::calc(Length::percent(100.0), Operator::subtract, Length::px(40.0)),

            // Layout::flow() or Layout::flex(), then row or column. Only flow wraps.
            layout: Layout::flow()
                .row()
                .wrap()
                .align(Align::Center)
                .justify_content(JustifyContent::SpaceBetween)
                .cross_size(CrossSize::Stretch),
            // How this element shares the room in a flex parent.
            flex: flex().grow(1.0).shrink(0.0).basis(Length::px(200.0)),
            gap: Length::px(8.0),
            padding: Padding::uniform(Length::px(8.0)).x(Length::px(12.0)).top(Length::Zero),
            scroll_direction: ScrollDirection::Vertical,
            // `Visible` also shows children outside of the element. The default
            // clips them. Elements further out still clip, by their own value.
            overflow: Overflow::Clip,

            // A color or a gradient.
            background: Gradient::linear(SideOrCorner::Bottom)
                .stop(Color::hex("#3B82F6"), Some(Length::percent(0.0)))
                .stop(Color::rgba(0, 0, 0, 128), Some(Length::percent(100.0))),
            color: Color::rgb(255, 255, 255),
            // Borders take a reference to the color.
            border: Border::uniform(Length::px(1.0), &gray)
                .bottom(Some(Length::px(2.0)), None),
            border_radius: BorderRadius::uniform(Length::px(8.0)).top_left(Length::Zero),
            box_shadow: vec![BoxShadow::new().color(Color::rgba(0, 0, 0, 60)).offset_y(2.0).blur(8.0)],
            // What is behind the element, as for frosted glass: `backdrop`, below.
            opacity: Opacity::new(0.9),

            // Text inside inherits these.
            font_size: 14.0,
            line_height: 1.5,
            font_weight: FontWeight::BOLD,
            font_variant: FontVariant::new().italic().underline().letter_spacing(1.0),
            text_wrap: TextWrap::NoWrap,

            transform: Transform::new([
                Translate::xy(Length::px(8.0), Length::Zero),
                Rotate::z(Angle::deg(45.0)),
                Scale::uniform(1.1),
            ]),
            cursor: Cursor::Pointer,
            // With `true`, the mouse and touches go to what is below this and
            // all of its children, as for a label over a picture.
            ignore_pointer: false,
            // There is only hover. Keep pressed, focused and selected in state.
            hover: {
                background: Color::transparent(),
            },
        }}>
            // Only `Text` aligns, and only in a flow or flex container.
            <Text style={{ text_align: TextAlign::Center }}>Text</Text>
        </Element>
    }
}
```

## Colors of the theme

A color of the theme is a `Box<dyn ColorLike>`, and `Color::rgb(...)` is a `Color`. The style takes either, but both sides of an `if` need one type. Give the other one the type of the theme:

```rust
use rfgui::style::{Color, ColorLike, Padding};
use rfgui::ui::{RsxNode, component, rsx};
use rfgui::view::{Element, Text};
use rfgui_components::use_theme;

fn clear() -> Box<dyn ColorLike> {
    Box::new(Color::transparent())
}

#[component]
fn Row(title: &str, selected: bool) -> RsxNode {
    let (theme, _) = use_theme();
    let background = if selected { theme.color.state.active.clone() } else { clear() };
    rsx! {
        <Element style={{
            padding: Padding::uniform(theme.spacing.sm),
            background: background,
            hover: { background: theme.color.state.hover.clone() },
        }}>
            <Text style={{ font_size: theme.typography.size.sm }}>{title}</Text>
        </Element>
    }
}
```

**A style value of the wrong type** is reported where it is written, as in ``the trait `IntoOptionalProp<Background>` is not implemented for `Box<Color>` ``. The property takes the type in the angle brackets.

`Color::display_p3(1.0, 0.2, 0.1)` is for colors more vivid than `rgb` has, with the numbers design tools give for Display P3. The window shows them in full where the screen can, by itself, and the nearest `rgb` color elsewhere.

`references/components.md` shows how to use colors of your own.

## Frosted glass

`backdrop` changes what is already drawn behind an element: one effect, or a list that applies in order.

```rust
use rfgui::style::{Backdrop, BorderRadius, Color, Length, Padding};
use rfgui::ui::{RsxNode, component, rsx};
use rfgui::view::{Element, Text};

#[component]
fn Glass(text: &str) -> RsxNode {
    rsx! {
        <Element style={{
            padding: Padding::uniform(Length::px(16.0)),
            border_radius: BorderRadius::uniform(Length::px(16.0)),
            backdrop: [Backdrop::blur(Length::px(20.0)), Backdrop::saturate(1.6)],
            // It shows only through a background that is not opaque.
            background: Color::rgba(255, 255, 255, 120),
        }}>
            <Text>{text}</Text>
        </Element>
    }
}
```

- `Backdrop::brightness`, `contrast` and `saturate` take a factor, and `1.0` changes nothing.
- `Backdrop::glass(Glass::new())` bends the picture like thick glass with round edges and puts light on them. `depth` is how far the edge reaches in, `refraction`, `dispersion` and `highlight` are amounts where `1.0` is strong, and `light(Angle::deg(-45.0))` says where the light comes from, clockwise from above. The rest of the list comes before it, wherever it is in the list: add a small `Backdrop::blur` for frosted glass. It shows best over a picture with details, with a large `border_radius`.
- The element sees what was drawn before it, so it has to come later in the tree or be on top.
- It sees nothing outside of an ancestor with a `transform` or an `opacity` below 1. To move or fade the glass, put these on the element that has the `backdrop`, not on one around it.
- `TransitionProperty::Backdrop` animates it, and so do keyframes. Effects at the same place in both lists change bit by bit, and one that only one list has comes or goes. Lists with different effects at the same place, such as a blur and a contrast, change at once. Every frame of it blurs again, so keep it short.

## States and transitions

```rust
use rfgui::style::{
    Border, BorderRadius, BoxShadow, Color, Cursor, FontWeight, Layout, Length, Padding,
    Transition, TransitionProperty,
};
use rfgui::ui::{RsxNode, component, rsx, use_state};
use rfgui::view::{Element, Text};

#[component]
fn Card(title: &str) -> RsxNode {
    let selected = use_state(|| false);
    let is_selected = selected.get();
    let accent = Color::rgb(59, 130, 246);
    rsx! {
        <Element
            style={{
                width: Length::px(240.0),
                layout: Layout::flow().column(),
                gap: Length::px(4.0),
                padding: Padding::uniform(Length::px(12.0)),
                background: Color::rgb(255, 255, 255),
                // Always there, so that nothing moves when it gets a color.
                border: Border::uniform(
                    Length::px(2.0),
                    &if is_selected { accent } else { Color::transparent() },
                ),
                border_radius: BorderRadius::uniform(Length::px(10.0)),
                box_shadow: vec![BoxShadow::new().color(Color::rgba(0, 0, 0, 40)).offset_y(2.0).blur(8.0)],
                cursor: Cursor::Pointer,
                hover: {
                    background: Color::rgb(240, 246, 255),
                },
                transition: [
                    Transition::new(TransitionProperty::BackgroundColor, 150).ease_in_out(),
                    Transition::new(TransitionProperty::BorderColor, 150).ease_in_out(),
                ],
            }}
            on_click={move |_| selected.update(|selected| *selected = !*selected)}
        >
            <Text style={{ font_weight: FontWeight::BOLD }}>{title}</Text>
        </Element>
    }
}
```

- A transition needs a value that changes. An element that is new is there at once; use an animation to let it appear.
- Font sizes, line heights and gradients have no transition.
- Move and resize with `transform`, and fade with `opacity`. Those are cheap. Animating a width, a padding or a gap computes the layout again for each frame.
- Do not animate with `use_interval`.

## Animations

```rust
use rfgui::style::{Animation, Animator, Keyframe, Length, Opacity, Transform, Translate};
use rfgui::ui::{RsxNode, component, rsx, use_platform};
use rfgui::{style, view::Element};

/// Fades in and moves up as it appears, unless the user prefers less motion.
#[component]
fn Appearing(children: Vec<RsxNode>) -> RsxNode {
    let animator = (!use_platform().reduce_motion).then(|| {
        Animator::new([Animation::new([
            Keyframe::new(0.0, style! {
                opacity: Opacity::new(0.0),
                transform: Transform::new([Translate::xy(Length::Zero, Length::px(12.0))]),
            }),
            Keyframe::new(1.0, style! {
                opacity: Opacity::new(1.0),
                transform: Transform::new([Translate::xy(Length::Zero, Length::Zero)]),
            }),
        ])])
        .duration(200)
        .ease_out()
    });
    rsx! { <Element style={{ animator: animator }}>{children}</Element> }
}
```

An animation starts when the element appears. Rendering again with an equal `Animator` does not restart it, and a different one does. An animation without a duration shows nothing. `.repeat(Repeat::Infinite)` keeps the window drawing, so remove the element when it is no longer needed.

## Positioning

`Position::absolute()` places an element against its parent, or against an element with a name. It takes no room from its siblings.

```rust
use rfgui::style::{
    ClipMode, Collision, CollisionBoundary, Color, Length, Operator, Padding, Position,
};
use rfgui::ui::{RsxNode, component, rsx, use_state};
use rfgui::view::{Element, Text};

#[component]
fn Popup() -> RsxNode {
    let open = use_state(|| false);
    let popup = open.get().then(|| {
        rsx! {
            <Element style={{
                position: Position::absolute()
                    .anchor("popup-owner")
                    .left(Length::Zero)
                    .top(Length::calc(Length::percent(100.0), Operator::plus, Length::px(4.0)))
                    .collision(Collision::FlipFit, CollisionBoundary::Viewport)
                    .clip(ClipMode::Viewport),
                padding: Padding::uniform(Length::px(8.0)),
                background: Color::rgb(30, 41, 59),
                color: Color::rgb(255, 255, 255),
            }}>
                <Text>Details</Text>
            </Element>
        }
    });
    rsx! {
        <Element>
            <Element anchor="popup-owner" on_click={move |_| open.update(|open| *open = !*open)}>
                <Text>Show details</Text>
            </Element>
            {popup}
        </Element>
    }
}
```

- The element with the `anchor` name has to come first in the tree.
- `ClipMode::Viewport` lets it go beyond the containers around it.
- Without a `width`, a positioned element is as wide as its content, also when its parent is narrower. Long text only wraps in one with a `max_width` or a `width`. A child with a width in percent needs one of them too.
- Use `Tooltip`, `Dialog`, `Select` or `event.show_menu()` in `on_context_menu` before building a popup.
