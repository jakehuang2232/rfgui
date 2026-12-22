//! Element trees the generated artifacts do not cover.

use super::*;
use crate::style::{Angle, ClipMode, Padding, Perspective, Rotate, TransformOrigin};
use crate::ui::{RsxNode, rsx};
use crate::view::{Element as Host, Image, ImageSource, Svg, Text};

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><circle cx="12" cy="12" r="11" fill="#2060e0"/></svg>"##;

fn at(x: f32, y: f32) -> Position {
    Position::absolute().left(Length::px(x)).top(Length::px(y))
}

fn shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new()
            .color(Color::rgba(0, 0, 0, 160))
            .offset_y(4.0)
            .blur(8.0),
    ]
}

fn block(position: Position, [width, height]: [f32; 2], color: Color) -> RsxNode {
    rsx! {
        <Host style={{
            position: position,
            width: Length::px(width),
            height: Length::px(height),
            background: color,
        }} />
    }
}

fn page(children: Vec<RsxNode>) -> RsxNode {
    rsx! {
        <Host style={{
            width: Length::px(400.0),
            height: Length::px(340.0),
            background: Color::rgb(240, 236, 228),
        }}>
            {children}
        </Host>
    }
}

/// Every kind of command inside a scroll container inside another.
pub(super) fn scrolled() -> RsxNode {
    let pixels: Arc<[u8]> = [200, 40, 90, 255, 30, 200, 90, 128].repeat(32).into();
    page(vec![rsx! {
        <Host style={{
            position: at(20.0, 10.0),
            width: Length::px(220.0),
            height: Length::px(200.0),
            background: Color::rgb(250, 250, 250),
            border_radius: Length::px(12.0),
            scroll_direction: ScrollDirection::Vertical,
            layout: Layout::flow().column().no_wrap(),
            padding: Padding::uniform(Length::px(10.0)),
        }}>
            <Host style={{
                width: Length::px(120.0),
                height: Length::px(40.0),
                background: Color::rgb(255, 255, 255),
                border_radius: Length::px(8.0),
                box_shadow: shadow(),
            }} />
            <Text style={{ font_size: 15.5, color: Color::rgb(20, 30, 60) }}>
                {"Scrolled text, drawn directly"}
            </Text>
            <Image
                source={ImageSource::Rgba { width: 8, height: 8, pixels }}
                style={{ width: Length::px(40.0), height: Length::px(40.0) }}
            />
            <Svg
                source={SvgSource::Content(SVG.to_owned())}
                style={{ width: Length::px(24.0), height: Length::px(24.0) }}
            />
            <Host style={{
                width: Length::px(150.0),
                height: Length::px(70.0),
                background: Color::rgba(40, 120, 220, 120),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                <Host style={{
                    width: Length::px(100.0),
                    height: Length::px(300.0),
                    background: Color::rgb(230, 160, 40),
                    box_shadow: shadow(),
                }}>
                    <Text style={{ font_size: 13.0 }}>{"Nested"}</Text>
                </Host>
            </Host>
            <Host style={{ width: Length::px(60.0), height: Length::px(600.0),
                background: Color::rgb(90, 60, 160) }} />
        </Host>
    }])
}

fn group(children: Vec<RsxNode>) -> RsxNode {
    rsx! {
        <Host style={{
            position: at(20.0, 20.0),
            width: Length::px(120.0),
            height: Length::px(90.0),
            opacity: Opacity::new(0.5),
        }}>
            {children}
        </Host>
    }
}

/// Two boxes in one group: apart, overlapping and apart again.
pub(super) fn boxes_in_a_group() -> [(&'static str, RsxNode); 3] {
    let boxes = |second: f32| {
        page(vec![group(vec![
            block(at(0.0, 0.0), [40.0, 40.0], Color::rgb(200, 30, 30)),
            block(at(second, 10.0), [40.0, 40.0], Color::rgb(30, 30, 200)),
        ])])
    };
    [
        ("boxes apart", boxes(60.0)),
        ("boxes overlapping", boxes(20.0)),
        ("boxes apart again", boxes(60.0)),
    ]
}

/// The kerned letters overlap, and with them the text cannot fade by itself.
pub(super) fn text_in_a_group() -> [(&'static str, RsxNode); 2] {
    let text = || {
        rsx! {
            <Text style={{ font_size: 34.0, color: Color::rgb(180, 20, 60) }}>{"WAVAfj"}</Text>
        }
    };
    let beside = block(at(4.0, 60.0), [40.0, 20.0], Color::rgb(30, 30, 200));
    [
        ("text alone", page(vec![group(vec![text()])])),
        (
            "text and a box apart",
            page(vec![group(vec![text(), beside])]),
        ),
    ]
}

/// The popup leaves the clip of the group it belongs to, and `between` is
/// painted over the group and under the popup.
pub(super) fn popup_of_a_covered_group() -> RsxNode {
    let popup = Position::absolute()
        .left(Length::px(50.0))
        .top(Length::px(50.0))
        .clip(ClipMode::Viewport);
    let owner = group(vec![
        block(at(0.0, 0.0), [80.0, 60.0], Color::rgb(200, 30, 30)),
        block(popup, [120.0, 80.0], Color::rgb(30, 160, 60)),
    ]);
    let between = block(at(60.0, 40.0), [150.0, 40.0], Color::rgb(30, 30, 200));
    page(vec![owner, between])
}

/// A box in nested scroll containers that is anchored to another element,
/// all of it seen in perspective.
pub(super) fn anchored_in_perspective() -> RsxNode {
    let anchored = Position::absolute()
        .anchor("trigger")
        .left(Length::px(10.0))
        .top(Length::percent(100.0))
        .clip(ClipMode::AnchorParent);
    let turned = Transform::new([Perspective::px(600.0), Rotate::y(Angle::deg(25.0))]);
    page(vec![rsx! {
        <Host style={{
            position: at(30.0, 30.0),
            width: Length::px(260.0),
            height: Length::px(200.0),
            background: Color::rgb(200, 210, 230),
            transform_origin: TransformOrigin::center(),
            transform: turned,
        }}>
            <Host anchor="trigger" style={{
                position: at(150.0, 20.0),
                width: Length::px(80.0),
                height: Length::px(20.0),
                background: Color::rgb(90, 90, 90),
            }} />
            <Host style={{
                width: Length::px(130.0),
                height: Length::px(150.0),
                background: Color::rgb(250, 250, 250),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                <Host style={{
                    width: Length::px(110.0),
                    height: Length::px(300.0),
                    background: Color::rgb(230, 160, 40),
                    scroll_direction: ScrollDirection::Vertical,
                }}>
                    <Host style={{
                        width: Length::px(90.0),
                        height: Length::px(500.0),
                        background: Color::rgb(60, 160, 140),
                    }}>
                        <Host style={{
                            position: anchored,
                            width: Length::px(60.0),
                            height: Length::px(50.0),
                            background: Color::rgb(200, 30, 30),
                            transform: Transform::new([Translate::x(Length::px(5.0))]),
                        }} />
                    </Host>
                </Host>
            </Host>
        </Host>
    }])
}

/// More rounded boxes, each clipping the next, than a stencil can tell apart.
pub(super) fn deeply_masked() -> RsxNode {
    let mut node = block(at(0.0, 0.0), [300.0, 300.0], Color::rgb(200, 30, 30));
    for level in 0..260 {
        let size = if level < 10 { 300.0 } else { 200.0 };
        node = rsx! {
            <Host style={{
                width: Length::px(size),
                height: Length::px(size),
                border_radius: Length::px(40.0),
            }}>
                {node}
            </Host>
        };
    }
    page(vec![node])
}
