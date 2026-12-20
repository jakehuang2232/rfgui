//! Scenario content every framework renders, so all four draw the same thing.

use crate::{WINDOW_HEIGHT, WINDOW_WIDTH};

/// Window background, RGB.
pub const BACKGROUND: [u8; 3] = [40, 44, 52];
/// Default text color.
pub const TEXT: [u8; 3] = [220, 220, 220];
/// Secondary text color.
pub const TEXT_DIM: [u8; 3] = [154, 160, 166];
/// Alternate text color of `text-recolor`.
pub const TEXT_ALT: [u8; 3] = [255, 200, 80];
/// Row backgrounds of `medium` and `list`: even rows, odd rows.
pub const ROW_EVEN: [u8; 3] = [30, 34, 40];
pub const ROW_ODD: [u8; 3] = [35, 39, 46];
/// Button background, and its hovered background.
pub const BUTTON: [u8; 3] = [62, 68, 81];
pub const BUTTON_HOVER: [u8; 3] = [82, 90, 107];
/// Cell colors of `partial`: resting, highlighted.
pub const CELL: [u8; 3] = [58, 63, 75];
pub const CELL_ACTIVE: [u8; 3] = [229, 192, 123];

pub const PALETTE: [[u8; 3]; 8] = [
    [224, 108, 117],
    [229, 192, 123],
    [152, 195, 121],
    [86, 182, 194],
    [97, 175, 239],
    [198, 120, 221],
    [209, 154, 102],
    [171, 178, 191],
];

pub fn palette(i: usize) -> [u8; 3] {
    PALETTE[i % PALETTE.len()]
}

pub fn default_n(scenario: &str) -> usize {
    match scenario {
        "medium" | "idle" => MEDIUM_ROWS,
        "list" => 1000,
        "partial" => 5000,
        "text-layout" => 2000,
        "text-recolor" => 500,
        "anim" => 1000,
        _ => 0,
    }
}

// `medium` and `idle`: a settings page of 40 rows, 5 widgets each.
pub const MEDIUM_ROWS: usize = 40;
pub const MEDIUM_ROW_HEIGHT: f32 = 32.0;

pub fn medium_label(i: usize) -> String {
    format!("Setting {i}")
}

pub fn medium_description(i: usize) -> String {
    format!("Description for setting {i}")
}

// `list`: fixed-height rows in a vertical scroller that fills the window.
pub const LIST_ROW_HEIGHT: f32 = 40.0;
pub const LIST_ICON: f32 = 24.0;
/// Pixels scrolled per frame.
pub const LIST_SCROLL_STEP: f32 = 24.0;

pub fn list_title(i: usize) -> String {
    format!("Item {i}")
}

pub fn list_subtitle(i: usize) -> String {
    format!("Subtitle for item {i} with some more words")
}

/// Scroll offset of the list at `frame`: a triangle wave between the top and
/// the bottom of `n` rows, moving `LIST_SCROLL_STEP` each frame.
pub fn list_scroll_offset(frame: u64, n: usize) -> f32 {
    let max = (n as f32 * LIST_ROW_HEIGHT - WINDOW_HEIGHT).max(0.0);
    if max == 0.0 {
        return 0.0;
    }
    let steps = (max / LIST_SCROLL_STEP).floor() as u64;
    if steps == 0 {
        return 0.0;
    }
    let phase = frame % (steps * 2);
    let step = if phase <= steps { phase } else { steps * 2 - phase };
    step as f32 * LIST_SCROLL_STEP
}

// `partial`: a grid of square cells as a column of rows. One cell is
// highlighted, and the highlight moves to the next cell every frame.
pub const PARTIAL_COLUMNS: usize = 91;
pub const PARTIAL_CELL: f32 = 12.0;
pub const PARTIAL_GAP: f32 = 2.0;

pub fn partial_active(frame: u64, n: usize) -> usize {
    (frame % n as u64) as usize
}

// `text-recolor`: single-line rows whose color flips every frame.
pub const RECOLOR_ROW_HEIGHT: f32 = 24.0;

pub fn recolor_text(i: usize) -> String {
    format!("Row {i}: list content with a few words")
}

pub fn recolor_color(frame: u64) -> [u8; 3] {
    if frame % 2 == 0 { TEXT } else { TEXT_ALT }
}

// `text-layout`: wrapped paragraphs of mixed Latin and CJK text.
const WORDS: [&str; 24] = [
    "layout", "render", "frame", "window", "retained", "pipeline", "texture", "glyph", "shaping",
    "cache", "viewport", "element", "scroll", "pointer", "surface", "compositor", "raster",
    "geometry", "baseline", "fragment", "style", "transition", "buffer", "shader",
];

/// Paragraph `i`: about 60 Latin words followed by one CJK sentence.
pub fn paragraph(i: usize) -> String {
    let mut out = String::with_capacity(520);
    let mut seed = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for word in 0..60 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        if word > 0 {
            out.push(if word % 12 == 0 { '.' } else { ' ' });
            if word % 12 == 0 {
                out.push(' ');
            }
        }
        out.push_str(WORDS[(seed % WORDS.len() as u64) as usize]);
    }
    out.push_str(&format!(
        ". 這是第 {i} 段的中文內容，用來測試中英文混合排版時的斷行與字型回退效能。"
    ));
    out
}

// `anim`: small squares whose position and opacity change every frame.
pub const ANIM_BOX: f32 = 8.0;

pub struct AnimBox {
    /// Top-left corner, logical pixels from the window's top-left.
    pub x: f32,
    pub y: f32,
    /// 0.2 to 1.0.
    pub opacity: f32,
    pub color: [u8; 3],
}

pub fn anim_box(i: usize, n: usize, frame: u64) -> AnimBox {
    let columns = ((n as f32 * 1.6).sqrt().ceil() as usize).max(1);
    let rows = n.div_ceil(columns).max(1);
    let cell_w = (WINDOW_WIDTH - 100.0) / columns as f32;
    let cell_h = (WINDOW_HEIGHT - 100.0) / rows as f32;
    let base_x = 50.0 + ((i % columns) as f32 + 0.5) * cell_w;
    let base_y = 50.0 + ((i / columns) as f32 + 0.5) * cell_h;
    let (t, i_f) = (frame as f32, i as f32);
    AnimBox {
        x: base_x + 40.0 * (t * 0.05 + i_f * 0.1).sin() - ANIM_BOX / 2.0,
        y: base_y + 40.0 * (t * 0.05 + i_f * 0.13).cos() - ANIM_BOX / 2.0,
        opacity: 0.6 + 0.4 * (t * 0.03 + i_f * 0.2).sin(),
        color: palette(i),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_offset_stays_in_range_and_moves_one_step() {
        let n = 1000;
        let max = n as f32 * LIST_ROW_HEIGHT - WINDOW_HEIGHT;
        let mut previous = list_scroll_offset(0, n);
        assert_eq!(previous, 0.0);
        for frame in 1..5000 {
            let offset = list_scroll_offset(frame, n);
            assert!((0.0..=max).contains(&offset));
            assert_eq!((offset - previous).abs(), LIST_SCROLL_STEP);
            previous = offset;
        }
    }
}
