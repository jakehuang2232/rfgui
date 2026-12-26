//! What a `font_variant` draws besides the glyphs of upright text.
use rfgui::style::{Color, FontVariant, Layout, Length, Padding, TextWrap};
use rfgui::time::Instant;
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::{Element, Text, TextArea, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

const SIZE: [u32; 2] = [200, 60];
const MARGIN: f32 = 20.0;

fn scene(width: f32, content: RsxNode) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::px(200.0),
            height: Length::px(60.0),
            padding: Padding::uniform(Length::px(MARGIN)),
            layout: Layout::flow().column().no_wrap(),
            font_size: 20.0,
            line_height: 1.0,
            color: Color::rgb(0, 0, 0),
        }}>
            <Element style={{
                width: Length::px(width),
                layout: Layout::flow().column().no_wrap(),
                text_wrap: TextWrap::NoWrap,
            }}>{content}</Element>
        </Element>
    }
}

fn text(content: &str, font_variant: FontVariant) -> RsxNode {
    rsx! { <Text style={{ font_variant: font_variant }}>{content}</Text> }
}

fn text_area(content: &str, font_variant: FontVariant) -> RsxNode {
    rsx! { <TextArea content={content} style={{ font_variant: font_variant }} /> }
}

/// The columns with ink in each row of pixels.
fn inked(
    gpu: &gpu::Gpu,
    viewport: &mut Viewport,
    root: &RsxNode,
) -> Result<Vec<Vec<usize>>, String> {
    let frame = viewport.render_rsx_offscreen_for_test(
        root,
        gpu.device.clone(),
        gpu.queue.clone(),
        SIZE,
        1.0,
        Instant::now(),
    )?;
    let pixels = gpu.read(&frame.texture, SIZE)?;
    let background = pixels[..4].to_vec();
    let rows = pixels.chunks_exact(SIZE[0] as usize * 4);
    Ok(rows
        .map(|row| {
            let pixels = row.chunks_exact(4).enumerate();
            let inked = pixels.filter(|(_, pixel)| **pixel != background[..]);
            inked.map(|(column, _)| column).collect()
        })
        .collect())
}

fn right_of(rows: &[Vec<usize>]) -> usize {
    rows.iter()
        .filter_map(|row| row.last())
        .copied()
        .max()
        .unwrap_or(0)
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_font_variant_is_drawn() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let normal = FontVariant::new();
    let draw =
        |viewport: &mut Viewport, width, content| inked(&gpu, viewport, &scene(width, content));
    let fresh = |width, content| draw(&mut Viewport::new(), width, content);

    // A line without gaps, as long as the text, through spaces and kerning.
    let unbroken = |rows: &[Vec<usize>]| {
        let is_line =
            |row: &&Vec<usize>| row.len() > 60 && row[row.len() - 1] - row[0] + 1 == row.len();
        rows.iter().filter(is_line).count()
    };
    for (name, content) in [
        ("text", text as fn(&str, FontVariant) -> RsxNode),
        ("text area", text_area),
    ] {
        assert_eq!(
            unbroken(&fresh(160.0, content("Text line", normal))?),
            0,
            "{name}"
        );
        for variant in [normal.underline(), normal.strikethrough()] {
            assert_eq!(
                unbroken(&fresh(160.0, content("Text line", variant))?),
                1,
                "{name}"
            );
        }
        let both = normal.underline().strikethrough();
        assert_eq!(
            unbroken(&fresh(160.0, content("Text line", both))?),
            2,
            "{name}"
        );
    }

    // The slanted end of the last letter is drawn outside of the text.
    let end = |rows: Vec<Vec<usize>>| right_of(&rows);
    let upright = end(fresh(160.0, text("dl", normal))?);
    assert!(end(fresh(160.0, text("dl", normal.italic()))?) > upright + 2);

    // The ellipsis comes and goes with the width.
    let words = "several words here";
    let whole = fresh(170.0, text(words, normal))?;
    let mut viewport = Viewport::new();
    for width in [170.0, 90.0, 60.0, 170.0] {
        let shown = draw(&mut viewport, width, text(words, normal.ellipsis()))?;
        assert_eq!(shown == whole, width == 170.0, "{width}");
        assert!(right_of(&shown) <= (MARGIN + width) as usize, "{width}");
    }
    Ok(())
}
