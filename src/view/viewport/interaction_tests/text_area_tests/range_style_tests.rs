//! Ranges of which only the text has a look of its own.

use super::*;
use crate::style::{Color, FontSize, FontWeight, Padding};
use crate::view::base_component::ElementTrait;
use crate::view::inline_formatting_context::InlineIfcTextPassPaintInput;

/// Red text to the second char, and a large one from the third to the seventh.
fn styled(content: &str, boxed: bool) -> Viewport {
    let content = content.to_string();
    let mut small = crate::style! { color: Color::hex("#ff0000") };
    let mut large = crate::style! {
        color: Color::hex("#ff0000"),
        font_size: FontSize::Em(2.0),
        font_weight: FontWeight::new(700),
    };
    if boxed {
        let around = crate::style! { padding: Padding::uniform(Length::Zero) };
        small = small + around.clone();
        large = large + around;
    }
    let mut view = mount(rsx! {
        <TextArea content={content} on_render={move |render: &mut TextAreaRenderString| {
            render.range(0..2).style(small.clone());
            render.range(3..7).style(large.clone());
        }} />
    });
    view.run_layout_pass();
    view
}

fn laid_out(view: &Viewport) -> Vec<InlineIfcTextPassPaintInput> {
    editor(view, |area| {
        let package = area.unified_inline_ifc_render_package(view.node_arena());
        (package.unwrap().paragraphs.iter())
            .map(|it| it.layout.ifc.text_pass_paint_input_ref().clone())
            .collect()
    })
}

/// The chars that are drawn in red.
fn red(view: &Viewport) -> usize {
    let paragraphs = laid_out(view);
    let glyphs = paragraphs.iter().flat_map(|input| {
        (input.glyphs.iter()).map(|glyph| input.batches[glyph.batch as usize].batch_key.brush)
    });
    glyphs
        .filter(|&brush| brush == Color::rgb(255, 0, 0))
        .count()
}

#[test]
fn a_look_of_the_text_alone_takes_no_node_and_is_laid_out_the_same() {
    for content in ["ab cdef gh", "ab c\nef gh", "\u{5e9}\u{5dc} cdef gh"] {
        let [boxed, plain] = [true, false].map(|boxed| styled(content, boxed));
        let nodes = |view: &Viewport| editor(view, |area| area.children.len());
        assert_eq!((nodes(&boxed), nodes(&plain)), (2, 0), "{content:?}");
        let places = |view: &Viewport| -> Vec<_> {
            let paragraphs = laid_out(view);
            let glyphs = paragraphs.iter().flat_map(|input| &input.glyphs);
            glyphs.map(|it| (it.glyph_id, it.x, it.y)).collect()
        };
        assert_eq!(places(&plain), places(&boxed), "{content:?}");
        // Text is put on the pixel grid from the same point.
        let from = |view: &Viewport| editor(view, |area| area.paint_snap_points(view.node_arena()));
        assert_eq!(from(&plain), from(&boxed), "{content:?}");
        let shown = content.chars().skip(3).take(4).filter(|&ch| ch != '\n');
        assert_eq!(red(&plain), 2 + shown.count(), "{content:?}");
    }
}

#[test]
fn what_is_composed_in_a_range_looks_like_it() {
    let mut view = styled("ab cdef gh", false);
    let before = red(&view);
    select(&mut view, 5, 5);
    view.dispatch_ime_preedit_event("xy".into(), None);
    view.run_layout_pass();
    assert_eq!(red(&view), before + 2);
}
