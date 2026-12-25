//! Scenario content every framework renders, so they all draw the same thing.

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
        "pages" => 60,
        "table" => 500,
        "feed" => 200,
        "split" => 60,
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
    let mut out = words(i as u64, 60);
    out.push_str(&format!(
        ". 這是第 {i} 段的中文內容，用來測試中英文混合排版時的斷行與字型回退效能。"
    ));
    out
}

/// `count` words that depend on `seed` only, a sentence every 12.
fn words(seed: u64, count: usize) -> String {
    let mut out = String::with_capacity(count * 9);
    let mut seed = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for word in 0..count {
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

// `pages`: every frame shows another page, back and forth between a simple and
// a complex one. Half of the frames show the medium page and a quarter the
// complex one, so the median frame is a switch to the former and the 95th
// percentile a switch to the latter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// A title, a line of text and a button.
    Simple,
    /// The `medium` page.
    Medium,
    /// A dashboard of `n` cards.
    Complex,
}

pub fn page(frame: u64) -> Page {
    match frame % 4 {
        0 => Page::Simple,
        2 => Page::Complex,
        _ => Page::Medium,
    }
}

pub const CARD_COLUMNS: usize = 4;
pub const CARD_WIDTH: f32 = 300.0;
pub const CARD_BARS: usize = 16;
pub const CARD_BAR_WIDTH: f32 = 10.0;
/// Height of the bar chart of a card.
pub const CARD_CHART: f32 = 40.0;
pub const CARD_TAGS: [&str; 3] = ["daily", "team", "synced"];

pub fn card_value(i: usize) -> String {
    format!("{},{:03}", 10 + i * 7 % 90, i * 379 % 1000)
}

/// Height of a bar, at most `CARD_CHART`.
pub fn card_bar(i: usize, bar: usize) -> f32 {
    4.0 + ((i * 31 + bar * 17) % 37) as f32
}

// `table`: rows of live figures. Every frame one row in `TABLE_PERIOD` gets
// new ones.
pub const TABLE_ROW_HEIGHT: f32 = 24.0;
pub const TABLE_PERIOD: u64 = 10;
/// Header and width of each column.
pub const TABLE_COLUMNS: [(&str, f32); 6] = [
    ("Symbol", 160.0),
    ("Price", 160.0),
    ("Change", 160.0),
    ("Volume", 200.0),
    ("High", 160.0),
    ("Low", 160.0),
];
/// Text color of a change up and of a change down.
pub const GAIN: [u8; 3] = [152, 195, 121];
pub const LOSS: [u8; 3] = [224, 108, 117];

/// How many times row `i` has changed by `frame`. It changes in the frames
/// where `frame % TABLE_PERIOD == i % TABLE_PERIOD`.
pub fn table_version(i: usize, frame: u64) -> u64 {
    (frame + TABLE_PERIOD - i as u64 % TABLE_PERIOD) / TABLE_PERIOD
}

/// The rows of `n` that change at `frame`.
pub fn table_changes(n: usize, frame: u64) -> impl Iterator<Item = usize> {
    ((frame % TABLE_PERIOD) as usize..n).step_by(TABLE_PERIOD as usize)
}

pub struct TableRow {
    /// One text for each of `TABLE_COLUMNS`.
    pub cells: [String; 6],
    /// Color of the change column.
    pub change_color: [u8; 3],
}

pub fn table_row(i: usize, version: u64) -> TableRow {
    let mix = (i as u64 * 7919 + version * 104_729) % 100_003;
    let price = 100.0 + mix as f64 / 100.0;
    let change = (mix % 1001) as f64 / 100.0 - 5.0;
    TableRow {
        cells: [
            format!("SYM{i:04}"),
            format!("{price:.2}"),
            format!("{change:+.2}%"),
            format!("{}", 1_000_000 + mix * 37),
            format!("{:.2}", price * 1.02),
            format!("{:.2}", price * 0.98),
        ],
        change_color: if change < 0.0 { LOSS } else { GAIN },
    }
}

// `feed`: messages of different heights, the newest on top. Every frame a new
// one arrives and the oldest leaves.
pub const FEED_AVATAR: f32 = 32.0;

/// Id of the newest message at `frame`; the `n - 1` before it follow.
pub fn feed_newest(frame: u64, n: usize) -> u64 {
    frame + n as u64 - 1
}

pub fn feed_author(id: u64) -> String {
    format!("User {}", id % 23)
}

pub fn feed_time(id: u64) -> String {
    format!("{:02}:{:02}", id / 60 % 24, id % 60)
}

/// 6 to 45 words.
pub fn feed_body(id: u64) -> String {
    words(id, 6 + (id * 13 % 40) as usize)
}

// `split`: two panes with a divider that is dragged back and forth. The text
// in the right one wraps to its width.
pub const SPLIT_DIVIDER: f32 = 4.0;
pub const SPLIT_ITEMS: usize = 24;
pub const SPLIT_ITEM_HEIGHT: f32 = 32.0;
const SPLIT_MIN: f32 = 240.0;
const SPLIT_STEP: f32 = 4.0;
const SPLIT_STEPS: u64 = 120;

/// Width of the left pane.
pub fn split_width(frame: u64) -> f32 {
    let phase = frame % (SPLIT_STEPS * 2);
    SPLIT_MIN + phase.min(SPLIT_STEPS * 2 - phase) as f32 * SPLIT_STEP
}

// `dashboard`: a page of records to operate, for the latency of single
// operations rather than the cost of frames that never stop changing.
pub const DASH_SIDEBAR: f32 = 200.0;
pub const DASH_NAV: [&str; 8] = [
    "Records",
    "Overview",
    "Reports",
    "Alerts",
    "Members",
    "Billing",
    "Audit log",
    "Settings",
];
pub const DASH_NAV_HEIGHT: f32 = 36.0;
pub const DASH_TOOLBAR: f32 = 56.0;
pub const DASH_FIELD: (f32, f32) = (240.0, 32.0);
pub const DASH_BUTTON: (f32, f32) = (110.0, 32.0);
pub const DASH_MENU: [&str; 8] = [
    "Export as CSV",
    "Export as JSON",
    "Print",
    "Duplicate",
    "Archive",
    "Share",
    "Rename",
    "Delete",
];
pub const DASH_MENU_ITEM: f32 = 28.0;
pub const DASH_HEADER_HEIGHT: f32 = 28.0;
pub const DASH_ROW_HEIGHT: f32 = 36.0;
/// Header and width of each column.
pub const DASH_COLUMNS: [(&str, f32); 5] = [
    ("Name", 260.0),
    ("Status", 140.0),
    ("Owner", 160.0),
    ("Amount", 140.0),
    ("Progress", 200.0),
];
/// Length of a full progress bar.
pub const DASH_PROGRESS: f32 = 160.0;
pub const DASH_STATUSES: [(&str, [u8; 3]); 4] = [
    ("Active", GAIN),
    ("Paused", CELL_ACTIVE),
    ("Failed", LOSS),
    ("Archived", TEXT_DIM),
];
pub const DASH_OVERVIEW_CARDS: usize = 12;

pub struct DashRecord {
    pub name: String,
    /// Index into `DASH_STATUSES`.
    pub status: usize,
    pub owner: &'static str,
    pub amount: u64,
    /// 0 to 1.
    pub progress: f32,
}

pub fn dash_record(i: usize) -> DashRecord {
    const OWNERS: [&str; 5] = ["Ada", "Grace", "Linus", "Margaret", "Dennis"];
    DashRecord {
        name: format!("Record {i}"),
        status: i % DASH_STATUSES.len(),
        owner: OWNERS[i * 7 % OWNERS.len()],
        // Neighbors are far apart, so that sorting moves every row.
        amount: (i as u64 * 7919 + 13) % 100_003,
        progress: (i * 37 % 101) as f32 / 100.0,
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

    #[test]
    fn a_table_row_changes_in_the_frames_that_name_it() {
        for frame in 1..50 {
            let changed: Vec<usize> = (0..95)
                .filter(|&i| table_version(i, frame) != table_version(i, frame - 1))
                .collect();
            assert_eq!(changed, table_changes(95, frame).collect::<Vec<_>>());
        }
    }
}
