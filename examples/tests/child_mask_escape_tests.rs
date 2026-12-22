//! What an `AnchorParent` clip lets out of a container is not cut by the
//! container's mask, however deep in it the element is, and stays when what is
//! around it goes out of view.
use rfgui::style::{
    BorderRadius, ClipMode, Color, Length, Opacity, Position, ScrollDirection, Transform, Translate,
};
use rfgui::time::Instant;
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::{Element, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

const SIZE: [u32; 2] = [120, 120];
const BACK: [u8; 3] = [0, 0, 0];
const CARD: [u8; 3] = [255, 255, 255];
const POPUP: [u8; 3] = [255, 0, 0];
const LATER: [u8; 3] = [0, 0, 255];

#[derive(Clone, Copy, Debug, Default)]
struct Case {
    /// The list, which has a mask and is in that of the card.
    list_fades: bool,
    /// The row around the popup.
    row_fades: bool,
    row_moves: bool,
    popup_fades: bool,
    /// The popup has a mask of its own.
    popup_is_round: bool,
    /// Below what the list shows.
    row_is_out: bool,
}

/// A round card with a trigger and a round list. The popup is in a row of the
/// list, hangs from the trigger, and reaches out of both.
fn scene(case: Case) -> RsxNode {
    let color = |[r, g, b]: [u8; 3]| Color::rgb(r, g, b);
    let place = |x: f32, y: f32| Position::absolute().left(Length::px(x)).top(Length::px(y));
    let faded = |fades| Opacity::new(if fades { 0.998 } else { 1.0 });
    let moved = if case.row_moves {
        Transform::new([Translate::x(Length::px(0.0))])
    } else {
        Transform::default()
    };
    let radius = |round: bool| BorderRadius::uniform(Length::px(if round { 20.0 } else { 0.0 }));
    rsx! {
        <Element style={{
            width: Length::px(120.0),
            height: Length::px(120.0),
            background: color(BACK),
        }}>
            <Element style={{
                position: place(10.0, 10.0),
                width: Length::px(100.0),
                height: Length::px(100.0),
                background: color(CARD),
                border_radius: radius(true),
            }}>
                <Element anchor="trigger" style={{
                    position: place(0.0, 0.0),
                    width: Length::px(10.0),
                    height: Length::px(10.0),
                }} />
                <Element style={{
                    position: place(20.0, 20.0),
                    width: Length::px(40.0),
                    height: Length::px(40.0),
                    border_radius: radius(true),
                    opacity: faded(case.list_fades),
                    scroll_direction: ScrollDirection::Vertical,
                }}>
                    <Element style={{
                        position: place(0.0, if case.row_is_out { 60.0 } else { 0.0 }),
                        width: Length::px(40.0),
                        height: Length::px(20.0),
                        opacity: faded(case.row_fades),
                        transform: moved,
                    }}>
                        <Element style={{
                            position: place(20.0, 20.0).anchor("trigger").clip(ClipMode::AnchorParent),
                            width: Length::px(100.0),
                            height: Length::px(100.0),
                            background: color(POPUP),
                            opacity: faded(case.popup_fades),
                            border_radius: radius(case.popup_is_round),
                        }}>
                            <Element style={{
                                width: Length::px(100.0),
                                height: Length::px(100.0),
                                background: color(POPUP),
                            }} />
                        </Element>
                    </Element>
                    <Element style={{
                        position: place(0.0, 0.0),
                        width: Length::px(100.0),
                        height: Length::px(40.0),
                        background: color(LATER),
                    }} />
                </Element>
            </Element>
        </Element>
    }
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_clip_lets_out_of_masks_and_of_what_is_out_of_view() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let mut failures = Vec::new();
    for bits in 0..32_u32 {
        let has = |bit: u32| bits & (1 << bit) != 0;
        let mut viewport = Viewport::new();
        // Out of the list and back in one viewport, which keeps what it can.
        for row_is_out in [false, true, false] {
            let case = Case {
                row_fades: has(0),
                row_moves: has(1),
                popup_fades: has(2),
                popup_is_round: has(3),
                list_fades: has(4),
                row_is_out,
            };
            let frame = viewport.render_rsx_offscreen_for_test(
                &scene(case),
                gpu.device.clone(),
                gpu.queue.clone(),
                SIZE,
                1.0,
                Instant::now(),
            )?;
            let pixels = gpu.read(&frame.texture, SIZE)?;
            let mut check = |what: &str, [x, y]: [u32; 2], expected: [u8; 3]| {
                let at = ((y * SIZE[0] + x) * 4) as usize;
                let actual = &pixels[at..at + 3];
                if std::iter::zip(actual, expected).any(|(a, b)| a.abs_diff(b) > 3) {
                    failures.push(format!("{case:?} {what}: {actual:?}"));
                }
            };
            check("the popup outside of the list", [90, 90], POPUP);
            check("the popup below the list", [50, 85], POPUP);
            check("what the list paints later", [50, 50], LATER);
            check("the corner of the list below the popup", [68, 68], POPUP);
            check("the corner of the card around the popup", [108, 108], BACK);
            check("beside the card", [115, 60], BACK);
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}
