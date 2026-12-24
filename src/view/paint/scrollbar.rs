use super::DrawRectOp;
use crate::view::base_component::{Rect, ScrollbarOverlayWitness};
use crate::view::render_pass::RectRenderMode;
use crate::view::render_pass::draw_rect_pass::RectPassParams;

/// The colors of a macOS overlay scrollbar: black at 50% and 5%, white at 55%
/// and 5%. AppKit blends in sRGB and the renderer blends linear light, where
/// these alphas come out the same over a light and a dark background.
struct Colors {
    thumb: [f32; 4],
    track: [f32; 4],
}

const BLACK: Colors = Colors {
    thumb: [0.0, 0.0, 0.0, 0.78],
    track: [0.0, 0.0, 0.0, 0.104],
};
const WHITE: Colors = Colors {
    thumb: [1.0, 1.0, 1.0, 0.31],
    track: [1.0, 1.0, 1.0, 0.009],
};

/// What the scrollbars of one scroll container paint, over its contents.
pub(crate) fn scrollbar_rects(witness: ScrollbarOverlayWitness) -> Vec<DrawRectOp> {
    let colors = if witness.is_light { WHITE } else { BLACK };
    let mut rects = Vec::new();
    for (track, thumb, look) in [
        (
            witness.vertical_track,
            witness.vertical_thumb,
            witness.vertical_look,
        ),
        (
            witness.horizontal_track,
            witness.horizontal_thumb,
            witness.horizontal_look,
        ),
    ] {
        let track = track.map(|track| (track, colors.track, look.opacity * look.expansion));
        let thumb = thumb.map(|thumb| (thumb, colors.thumb, look.opacity));
        rects.extend(
            track
                .into_iter()
                .chain(thumb)
                .filter(|&(_, _, opacity)| opacity > 0.0)
                .map(|(rect, color, opacity)| capsule(rect, color, opacity)),
        );
    }
    rects
}

fn capsule(rect: Rect, color: [f32; 4], opacity: f32) -> DrawRectOp {
    let mut params = RectPassParams {
        position: [rect.x, rect.y],
        size: [rect.width, rect.height],
        fill_color: color,
        opacity,
        ..Default::default()
    };
    params.set_border_width(0.0);
    params.set_border_radius(rect.width.min(rect.height) * 0.5);
    DrawRectOp {
        params,
        mode: RectRenderMode::FillOnly,
    }
}

#[cfg(test)]
mod tests;
