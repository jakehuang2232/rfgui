use super::*;
use crate::view::base_component::{Rect, ScrollbarLook, ScrollbarOverlayWitness};

fn painted(look: ScrollbarLook) -> Vec<([f32; 2], f32)> {
    let track = Rect {
        x: 86.0,
        y: 3.0,
        width: 11.0,
        height: 74.0,
    };
    let rects = scrollbar_rects(ScrollbarOverlayWitness {
        vertical_track: Some(track),
        vertical_thumb: Some(Rect {
            height: 30.0,
            ..track
        }),
        horizontal_track: None,
        horizontal_thumb: None,
        vertical_look: look,
        horizontal_look: ScrollbarLook::HIDDEN,
        is_light: false,
        device_scale: 1.0,
    });
    let paint = |op: &DrawRectOp| (op.params.size, op.params.opacity);
    rects.iter().map(paint).collect()
}

#[test]
fn a_track_comes_up_under_the_thumb_as_the_scrollbar_widens() {
    let (track, thumb) = ([11.0, 74.0], [11.0, 30.0]);
    let look = |opacity, expansion| ScrollbarLook { opacity, expansion };
    assert_eq!(painted(ScrollbarLook::HIDDEN), []);
    assert_eq!(painted(look(1.0, 0.0)), [(thumb, 1.0)]);
    assert_eq!(painted(look(1.0, 0.5)), [(track, 0.5), (thumb, 1.0)]);
    assert_eq!(painted(look(0.5, 1.0)), [(track, 0.5), (thumb, 0.5)]);
}
