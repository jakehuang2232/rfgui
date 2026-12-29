use super::*;

/// The ends of each line's stops, read off the stops themselves.
fn extents_of_stops(context: &InlineFormattingContext) -> Vec<InlineIfcCaretExtent> {
    let mut extents: Vec<InlineIfcCaretExtent> = Vec::new();
    for stop in context.visual_caret_stops_ref() {
        match extents
            .iter_mut()
            .find(|extent| extent.line_index == stop.line_index && extent.source == stop.source)
        {
            Some(extent) => {
                if stop.byte_index < extent.first_byte {
                    (extent.first_byte, extent.first_x) = (stop.byte_index, stop.x);
                }
                if stop.byte_index > extent.last_byte {
                    (extent.last_byte, extent.last_x) = (stop.byte_index, stop.x);
                }
            }
            None => extents.push(InlineIfcCaretExtent {
                line_index: stop.line_index,
                source: stop.source,
                first_byte: stop.byte_index,
                first_x: stop.x,
                last_byte: stop.byte_index,
                last_x: stop.x,
            }),
        }
    }
    extents.sort_by_key(|extent| (extent.line_index, extent.source.0));
    extents
}

fn assert_extents_match_stops(context: &InlineFormattingContext) {
    let expected = extents_of_stops(context);
    let mut sources: Vec<_> = expected.iter().map(|extent| extent.source).collect();
    sources.sort_by_key(|source| source.0);
    sources.dedup();
    let mut actual: Vec<_> = sources
        .iter()
        .flat_map(|&source| context.caret_extents_for_source(source).copied())
        .collect();
    actual.sort_by_key(|extent| (extent.line_index, extent.source.0));
    assert_eq!(actual, expected, "text={:?}", context.backing_text());

    for source in sources {
        let carets = context.carets_for_source(source);
        let ends: Vec<_> = carets
            .lines()
            .iter()
            .map(|xs| (xs[0], *xs.last().unwrap()))
            .collect();
        let extents: Vec<_> = context
            .caret_extents_for_source(source)
            .map(|extent| (extent.first_x, extent.last_x))
            .collect();
        assert_eq!(ends, extents);
    }
}

#[test]
fn caret_extents_are_the_ends_of_the_caret_stops() {
    for text in [
        "",
        "\n",
        "\n\n",
        "abc\n\n",
        " \t  \n \n",
        "abc\r\ndef\u{2028}ghi\u{2029}",
        "office ffi café e\u{301} 中文日本語 👨‍👩‍👧‍👦 🇹🇼",
        "कर्मक्षेत्र हिन्दी বাংলা தமிழ் ภาษาไทย",
        "hello שלום world مرحبا 123 שלום\nمرحبا",
        "\u{202b}abc 123\u{202c} xyz \u{2067}مرحبا\u{2069}",
        "first line with many words and trailing spaces    \nTail ",
    ] {
        for width in [1.0, 48.0, 120.0, 400.0] {
            for wrap in [true, false] {
                for align in [InlineIfcAlignment::Left, InlineIfcAlignment::Center] {
                    let options = InlineIfcLayoutOptions::new(Some(width), wrap).with_align(align);
                    assert_extents_match_stops(&InlineFormattingContext::build_with_options(
                        plain_text_input(text),
                        options,
                    ));
                }
            }
        }
    }
}

#[test]
fn carets_of_each_text_stay_with_it_around_a_box() {
    // Wide enough for all of it on one line, then for each part alone.
    for (width, size_line) in [(400.0, 0), (100.0, 2)] {
        let context = InlineFormattingContext::build_with_options(
            InlineIfcInput::new(vec![
                InlineIfcItem::TextSpan {
                    source: OUTER,
                    text: "Variant".into(),
                    style: None,
                },
                InlineIfcItem::AtomicInlineBox {
                    source: BOX_NODE,
                    measurement: measured_box(100.0, 30.0),
                },
                InlineIfcItem::TextSpan {
                    source: INNER,
                    text: "Size".into(),
                    style: None,
                },
            ]),
            InlineIfcLayoutOptions::new(Some(width), true),
        );
        for (source, line_index, chars) in [(OUTER, 0, 7), (INNER, size_line, 4)] {
            let extents: Vec<_> = context.caret_extents_for_source(source).collect();
            assert_eq!(extents.len(), 1, "width={width}");
            assert_eq!(extents[0].line_index, line_index);

            let glyphs: Vec<_> = context
                .glyph_items_ref()
                .iter()
                .filter(|glyph| glyph.source == source)
                .collect();
            let (first, last) = (glyphs[0], glyphs[glyphs.len() - 1]);
            let carets = context.carets_for_source(source);
            assert_eq!(carets.lines().len(), 1);
            let xs = &carets.lines()[0];
            assert_eq!(xs.len(), chars + 1);
            assert!(xs.is_sorted_by(|a, b| a < b));
            assert!((xs[0] - first.x).abs() < 0.01);
            assert!((xs[chars] - (last.x + last.advance)).abs() < 0.01);
        }
    }
}

#[test]
fn a_text_before_a_span_is_not_on_the_line_the_span_wraps_to() {
    // The text of the span starts with a space, so its edge ends the first
    // line, or else the second line starts with the edge.
    for (inner, edge_line) in [(" bbbb", 0), ("bbbb", 1)] {
        let text = |source, text: &str| InlineIfcItem::TextSpan {
            source,
            text: text.into(),
            style: None,
        };
        let context = InlineFormattingContext::build_with_options(
            InlineIfcInput::new(vec![
                text(OUTER, "aaaa "),
                InlineIfcItem::Span {
                    source: ROOT,
                    style: None,
                    children: vec![text(INNER, inner)],
                    edge_insets: [6.0, 0.0],
                },
            ]),
            InlineIfcLayoutOptions::new(Some(50.0), true),
        );
        assert_eq!(context.inline_box_placements()[0].line_index, edge_line);

        let lines = |source| {
            (context.caret_extents_for_source(source))
                .map(|extent| extent.line_index)
                .collect::<Vec<_>>()
        };
        assert_eq!(lines(OUTER), [0]);
        assert_eq!(lines(INNER).last(), Some(&1));
        // No space at the end of the first line is drawn.
        assert_eq!(context.glyph_items_ref().len(), 8, "{inner:?}");
    }
}

#[test]
fn caret_extents_match_the_stops_among_nested_sources_and_boxes() {
    for width in [1.0, 50.0, 150.0, 400.0] {
        assert_extents_match_stops(&fixture(width));
        let mut input = cache_fixture_input();
        input.items.insert(
            0,
            InlineIfcItem::AtomicInlineBox {
                source: SECOND_BOX_NODE,
                measurement: measured_box(30.0, 60.0),
            },
        );
        input.items.push(InlineIfcItem::TextSpan {
            source: INNER,
            text: "שלום \n\n مرحبا tail\n".into(),
            style: Some(style_with_size([20, 30, 40, 255], 700, 24.0)),
        });
        assert_extents_match_stops(&InlineFormattingContext::build_with_options(
            input,
            InlineIfcLayoutOptions::new(Some(width), true),
        ));
    }
}
