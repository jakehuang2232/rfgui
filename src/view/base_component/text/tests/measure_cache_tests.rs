use super::*;

#[test]
fn shared_measure_cache_separates_wrap_and_nowrap_layouts() {
    let content = "shared cache wraps this sentence across several lines";
    let width = Some(82.0);
    let font_size = 14.0;
    let line_height = 1.25;
    let font_weight = 400;
    let align = InlineIfcAlignment::Left;
    let fonts: Vec<String> = Vec::new();

    let (_, wrap_height_first) = measure_text_size(
        content,
        width,
        true,
        font_size,
        line_height,
        font_weight,
        crate::style::FontVariant::NORMAL,
        align,
        &fonts,
    );
    let (_, nowrap_height_second) = measure_text_size(
        content,
        width,
        false,
        font_size,
        line_height,
        font_weight,
        crate::style::FontVariant::NORMAL,
        align,
        &fonts,
    );
    assert!(
        wrap_height_first > nowrap_height_second + 1.0,
        "nowrap measurement must not reuse the prior wrapped cache entry"
    );

    let content = "shared cache nowrap first still wraps later";
    let (_, nowrap_height_first) = measure_text_size(
        content,
        width,
        false,
        font_size,
        line_height,
        font_weight,
        crate::style::FontVariant::NORMAL,
        align,
        &fonts,
    );
    let (_, wrap_height_second) = measure_text_size(
        content,
        width,
        true,
        font_size,
        line_height,
        font_weight,
        crate::style::FontVariant::NORMAL,
        align,
        &fonts,
    );
    assert!(
        wrap_height_second > nowrap_height_first + 1.0,
        "wrapped measurement must not reuse the prior nowrap cache entry"
    );
}

#[test]
fn per_text_layout_cache_only_retains_recent_widths() {
    let mut text = Text::from_content("bounded per-node layout cache");
    for width in 20..40 {
        let _ = text.relayout_from_base(Some(width as f32), true);
    }

    assert_eq!(text.layout_cache.len(), 4);
}

#[test]
fn text_measure_clears_layout_dirty() {
    let mut a = arena();
    let mut text = Text::from_content("measured text");
    text.measure(
        LayoutConstraints {
            max_width: 200.0,
            max_height: 120.0,
            viewport_width: 200.0,
            viewport_height: 120.0,
            percent_base_width: Some(200.0),
            percent_base_height: Some(120.0),
        },
        &mut a,
    );

    assert!(!text.local_dirty_flags().intersects(DirtyFlags::LAYOUT));
}

#[test]
fn clean_text_measure_with_same_constraints_skips_relayout() {
    let mut a = arena();
    let mut text = Text::from_content("cached text");
    let constraints = LayoutConstraints {
        max_width: 200.0,
        max_height: 120.0,
        viewport_width: 200.0,
        viewport_height: 120.0,
        percent_base_width: Some(200.0),
        percent_base_height: Some(120.0),
    };
    text.measure(constraints, &mut a);

    crate::view::base_component::reset_text_measure_profile();
    crate::view::base_component::set_text_measure_profile_enabled(true);
    text.measure(constraints, &mut a);
    crate::view::base_component::set_text_measure_profile_enabled(false);
    let profile = crate::view::base_component::take_text_measure_profile();

    assert_eq!(profile.relayout_from_base_calls, 0);
    assert_eq!(profile.measure_text_layout_calls, 0);
}

/// A text that may wrap is shaped once, for its natural width, and its lines
/// are laid out from that shaping: as if it had been shaped at that width.
#[test]
fn lines_laid_out_again_are_those_of_a_text_shaped_at_that_width() {
    let shape = |content: &str, width, allow_wrap, align| {
        let options = InlineIfcLayoutOptions::new(width, allow_wrap).with_align(align);
        let input = InlineIfcInput::new(vec![InlineIfcItem::TextSpan {
            source: InlineIfcSourceId(1),
            text: content.into(),
            style: None,
        }]);
        InlineFormattingContext::build_with_options(input, options)
    };
    for content in [
        " ",
        "one",
        "some words that wrap, and  a-verylongwordthatdoesnotfit   ",
        "first line \nsecond\n\n  fourth line\n",
        "中文會在每個字之間換行，標點不會在行首。mixed words",
        "עברית and english in one line",
        "שתי מילים  ",
    ] {
        let natural = shape(content, None, true, InlineIfcAlignment::Left);
        let one_line = shape(content, None, false, InlineIfcAlignment::Left);
        let width = |context: &InlineFormattingContext| context.measure_content_size().0;
        assert_eq!(width(&natural), width(&one_line), "{content:?}");
        // One line that fits stays, at exactly its width and with room to
        // spare.
        for room in [0.0, 100.0] {
            if !natural.has_one_line() {
                break;
            }
            let options = InlineIfcLayoutOptions::new(Some(width(&natural) + room), true);
            let kept =
                shape(content, None, true, InlineIfcAlignment::Left).into_fitting_line_for(options);
            let fresh = shape(content, options.max_width, true, options.align);
            assert_eq!(kept.cache_key(), fresh.cache_key());
            assert_eq!(kept.measure_content_size(), fresh.measure_content_size());
            let mut lines = kept.text_layout_snapshot();
            lines.lines[0].width = fresh.text_layout_snapshot_ref().lines[0].width;
            assert_eq!(
                &lines,
                fresh.text_layout_snapshot_ref(),
                "{content:?} with {room} to spare"
            );
            assert_eq!(kept.visual_caret_stops_ref(), fresh.visual_caret_stops_ref());
        }
        let mut previous = natural;
        for (width, align) in [
            (90.0, InlineIfcAlignment::Left),
            (40.0, InlineIfcAlignment::Right),
            (1.0, InlineIfcAlignment::Center),
            (400.0, InlineIfcAlignment::Center),
            (90.0, InlineIfcAlignment::Left),
        ] {
            let options = InlineIfcLayoutOptions::new(Some(width), true).with_align(align);
            let again = previous.with_lines_for(options);
            let fresh = shape(content, Some(width), true, align);
            assert_eq!(again.cache_key(), fresh.cache_key());
            assert_eq!(again.measure_content_size(), fresh.measure_content_size());
            assert_eq!(
                again.text_layout_snapshot_ref(),
                fresh.text_layout_snapshot_ref(),
                "{content:?} at {width}"
            );
            previous = again;
        }
    }
}

/// Neither of the two measures of a text that may wrap leaves a shaping
/// behind besides the one it is painted from.
#[test]
fn a_wrapping_text_keeps_only_the_shaping_it_is_painted_from() {
    let mut a = arena();
    let mut text = Text::from_content("kept once, wherever its lines break");
    let constraints = LayoutConstraints {
        max_width: 90.0,
        max_height: 120.0,
        viewport_width: 200.0,
        viewport_height: 120.0,
        percent_base_width: Some(90.0),
        percent_base_height: Some(120.0),
    };
    text.measure(constraints, &mut a);
    assert_eq!(text.layout_cache.len(), 1);
    assert!(text.measured_size().1 > 30.0);
    // The node's cache, the shared one and the text itself.
    let shaped = text.shaped_context_for_test().expect("shaped");
    assert_eq!(std::sync::Arc::strong_count(shaped), 3);
}
