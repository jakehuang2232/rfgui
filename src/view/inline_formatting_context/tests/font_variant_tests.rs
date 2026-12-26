use super::*;

const NORMAL: FontVariant = FontVariant::new();

fn text(content: &str, font_variant: FontVariant) -> InlineIfcInput {
    InlineIfcInput::new(vec![InlineIfcItem::TextSpan {
        source: INNER,
        text: content.to_string(),
        style: Some(InlineIfcStyle {
            font_size: 20.0,
            font_variant,
            ..InlineIfcStyle::default()
        }),
    }])
}

fn one_line(ellipsis_at: Option<f32>) -> InlineIfcLayoutOptions {
    InlineIfcLayoutOptions::new(None, false).with_ellipsis_at(ellipsis_at)
}

fn shape(content: &str, font_variant: FontVariant) -> InlineFormattingContext {
    InlineFormattingContext::build_with_options(text(content, font_variant), one_line(None))
}

/// The bytes of the text whose glyphs are shown, and where the last one ends.
fn shown(context: &InlineFormattingContext) -> (Vec<usize>, f32) {
    let glyphs = context.glyph_items_ref();
    let starts = glyphs.iter().map(|glyph| glyph.cluster_range.start);
    let right = glyphs.iter().map(|glyph| glyph.x + glyph.advance);
    (starts.collect(), right.fold(0.0, f32::max))
}

#[test]
fn italic_text_has_an_italic_face_or_slanted_glyphs() {
    let upright = shape("word", NORMAL);
    let italic = shape("word", NORMAL.italic());
    for (upright, italic) in upright
        .glyph_items_ref()
        .iter()
        .zip(italic.glyph_items_ref())
    {
        assert_eq!(upright.skew, 0);
        let other_face =
            (upright.font_data_id, upright.font_index) != (italic.font_data_id, italic.font_index);
        assert!(other_face || italic.skew != 0);
    }
    assert_eq!(upright.overhang(100.0)[2], 0.0);
    assert!(italic.overhang(100.0)[2] > 0.0);
}

#[test]
fn letter_spacing_is_added_after_each_letter() {
    let (_, plain) = shown(&shape("word", NORMAL));
    for spacing in [3.0, -1.0] {
        let (_, spaced) = shown(&shape("word", NORMAL.letter_spacing(spacing)));
        assert!((spaced - plain - 4.0 * spacing).abs() < 0.01);
    }
}

#[test]
fn each_line_of_a_text_has_one_rule_of_each_kind() {
    // Kerning moves the "e" closer to the "T", and the letters of the second
    // line come from two fonts.
    let context = shape("Text\nab 中文", NORMAL.underline().strikethrough());
    let input = context.text_pass_paint_input_ref();
    assert_eq!(input.rules.len(), 4);
    for (line, rules) in input.lines.iter().zip(input.rules.chunks(2)) {
        let glyphs = input
            .glyphs
            .iter()
            .filter(|glyph| input.lines[glyph.line as usize].line_index == line.line_index);
        let right = glyphs.map(|glyph| glyph.x + glyph.advance);
        let right = right.fold(0.0, f32::max);
        let [under, through] = rules else {
            unreachable!()
        };
        for rule in rules {
            assert_eq!(rule.rect.x, 0.0);
            assert!((rule.rect.right() - right).abs() < 0.01);
            assert!(rule.rect.height > 0.0);
        }
        assert!(through.rect.y < under.rect.y);
    }
}

#[test]
fn a_line_that_is_too_wide_ends_in_an_ellipsis() {
    let content = "several words 中文 on one line";
    let whole = shape(content, NORMAL);
    let (all, width) = shown(&whole);

    let input = text(content, NORMAL);
    let mut cache = InlineIfcCache::new();
    let mut previous = 0;
    for at in [0.0, 60.0, 150.0, width - 1.0] {
        let update = cache.update_with_options(&input, one_line(Some(at)));
        let context = update.entry.context();
        let (cut, right) = shown(context);
        assert!(cut.len() < all.len() && cut.len() >= previous);
        assert_eq!(cut, all[..cut.len()]);
        let last = context.glyph_items_ref().last().unwrap().glyph_id;
        assert_eq!(last, shape("…", NORMAL).glyph_items_ref()[0].glyph_id);
        // The ellipsis is there even without room for it.
        assert!(right <= at + 0.02 || cut.len() == 1);
        // The rest shows once there is room for it.
        assert_eq!(context.line_stays_from_width(), None);
        previous = cut.len();
    }

    let fits = cache.update_with_options(&input, one_line(Some(width)));
    assert_eq!(shown(fits.entry.context()).0, all);
    // Spaces do not show, so none are cut off.
    let spaces = InlineFormattingContext::build_with_options(
        text(&format!("{content}   "), NORMAL),
        one_line(Some(width)),
    );
    assert_eq!(shown(&spaces).0[..all.len()], all);
}

#[test]
fn text_that_wraps_has_no_ellipsis() {
    let options = InlineIfcLayoutOptions::new(Some(60.0), true);
    assert_eq!(options.with_ellipsis_at(Some(60.0)), options);
}
