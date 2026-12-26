use super::*;
use std::collections::BTreeMap;

/// What a source paints and where, worked out glyph by glyph from what Parley
/// reports, with every source, style and line looked up for each.
type ExpectedText = (
    InlineIfcTextPassPaintInput,
    BTreeMap<usize, InlineIfcPaintRect>,
);

fn expected_texts(context: &InlineFormattingContext) -> BTreeMap<u64, ExpectedText> {
    let hidden = context.soft_wrap_trailing_whitespace_ranges();
    let mut texts = BTreeMap::<u64, ExpectedText>::new();
    for (line_index, line) in context.layout.lines().enumerate() {
        let metrics = line.metrics();
        let mut consumed = BTreeMap::new();
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                continue;
            };
            let run = glyph_run.run();
            let consumed = consumed.entry(run.index()).or_insert(0);
            let clusters: Vec<_> = run
                .visual_clusters()
                .flat_map(|cluster| cluster.glyphs().map(move |_| cluster.text_range()))
                .skip(*consumed)
                .collect();
            for (glyph, cluster) in glyph_run.positioned_glyphs().zip(clusters) {
                *consumed += 1;
                if hidden.iter().any(|range| range.contains(&cluster.start)) {
                    continue;
                }
                let source = context.source_for_byte(cluster.start).unwrap();
                let style = context.style_at_byte(cluster.start).unwrap();
                let (ascent, descent) = (run.font_metrics().ascent, run.font_metrics().descent);
                let shift = inline_vertical_align_offset(
                    style.vertical_align,
                    metrics.block_min_coord,
                    metrics.line_height,
                    metrics.baseline - ascent,
                    ascent + descent,
                );

                let (input, rects) = texts.entry(source.0).or_default();
                if input.lines.last().map(|line| line.line_index) != Some(line_index) {
                    input.lines.push(line_input(line_index, &line));
                }
                let coords = run.normalized_coords().iter();
                let coords = coords.map(|coord| coord.to_bits()).collect::<Vec<_>>();
                let batch_key = InlineIfcTextPaintBatchKey {
                    brush: style.brush,
                    font_data_id: run.font().data.id(),
                    font_index: run.font().index,
                    normalized_coords_hash: match coords.as_slice() {
                        [] => 0,
                        coords => hash_inline_ifc_value(&coords),
                    },
                    font_size_bits: run.font_size().to_bits(),
                    font_weight: style.font_weight,
                    skew: 0,
                };
                input.glyphs.push(InlineIfcTextPassGlyphInput {
                    glyph_id: glyph.id,
                    x: glyph.x,
                    y: glyph.y + shift,
                    advance: glyph.advance,
                    cluster_start: cluster.start as u32,
                    cluster_end: cluster.end as u32,
                    line: input.lines.len() as u32 - 1,
                    batch: batch_of_glyph(
                        &mut input.batches,
                        source,
                        batch_key,
                        run.font(),
                        &coords,
                    ),
                });

                let top = metrics.baseline - ascent + shift;
                let (right, bottom) = (glyph.x + glyph.advance, top + ascent + descent);
                let rect = rects.entry(line_index).or_insert(InlineIfcPaintRect {
                    x: glyph.x,
                    y: top,
                    width: glyph.advance,
                    height: ascent + descent,
                });
                let right = right.max(rect.x + rect.width);
                let bottom = bottom.max(rect.y + rect.height);
                rect.x = rect.x.min(glyph.x);
                rect.y = rect.y.min(top);
                rect.width = right - rect.x;
                rect.height = bottom - rect.y;
            }
        }
    }
    texts
}

fn assert_reads_texts_like_parley(input: InlineIfcInput, options: InlineIfcLayoutOptions) {
    let context = InlineFormattingContext::build_with_options(input, options);
    let mut texts = context.take_source_texts();
    let mut expected = expected_texts(&context);
    let mut sources: Vec<_> = (context.source_ranges().iter())
        .map(|range| range.source)
        .collect();
    sources.sort_by_key(|source| source.0);
    sources.dedup();
    let message = format!("text={:?} options={options:?}", context.backing_text());
    for source in sources {
        let (input, rects) = expected.remove(&source.0).unwrap_or_default();
        assert_eq!(texts.take(source), input, "{message}");

        let shown: Vec<_> = (rects.into_iter())
            .filter(|(_, rect)| rect.width > 0.0 && rect.height > 0.0)
            .collect();
        let actual = context.source_text_line_rects(source);
        assert_eq!(actual.len(), shown.len(), "{message}");
        for (actual, expected) in actual.iter().zip(&shown) {
            assert_eq!(actual.0, expected.0, "{message}");
            for (actual, expected) in [
                (actual.1.x, expected.1.x),
                (actual.1.y, expected.1.y),
                (actual.1.width, expected.1.width),
                (actual.1.height, expected.1.height.max(1.0)),
            ] {
                assert!((actual - expected).abs() < 0.01, "{message}");
            }
        }
    }
    assert!(expected.is_empty(), "{message}");
}

/// Texts of several sizes, weights and alignments around a box and in a span.
fn mixed_input(texts: [&str; 3]) -> InlineIfcInput {
    let [first, second, third] = texts.map(str::to_string);
    let aligned = InlineIfcStyle {
        vertical_align: crate::style::VerticalAlign::Top,
        ..style_with_size([2, 2, 2, 255], 700, 11.0)
    };
    InlineIfcInput::new(vec![
        InlineIfcItem::TextSpan {
            source: OUTER,
            text: first,
            style: Some(style_with_size([1, 1, 1, 255], 400, 26.0)),
        },
        InlineIfcItem::Span {
            source: ROOT,
            style: Some(aligned),
            children: vec![InlineIfcItem::TextSpan {
                source: INNER,
                text: second,
                style: None,
            }],
            edge_insets: [4.0, 4.0],
        },
        InlineIfcItem::AtomicInlineBox {
            source: BOX_NODE,
            measurement: measured_box(20.0, 30.0),
        },
        InlineIfcItem::TextSpan {
            source: SECOND_BOX_NODE,
            text: third,
            style: None,
        },
    ])
}

#[test]
fn one_walk_reads_the_texts_as_parley_lays_them_out() {
    let texts = [
        "",
        "\n\n",
        " \t  \n \n",
        "abc\r\ndef\u{2028}ghi",
        "office ffi café e\u{301} 中文日本語 👨‍👩‍👧‍👦 🇹🇼",
        "hello שלום world مرحبا 123 שלום\nمرحبا",
        "first line with many words and trailing spaces    \nTail ",
    ];
    for (width, align) in [
        (1.0, InlineIfcAlignment::Left),
        (90.0, InlineIfcAlignment::Center),
        (90.0, InlineIfcAlignment::Left),
        (600.0, InlineIfcAlignment::Right),
    ] {
        let options = InlineIfcLayoutOptions::new(Some(width), true).with_align(align);
        for (index, text) in texts.into_iter().enumerate() {
            assert_reads_texts_like_parley(plain_text_input(text), options);
            let others = [1, 4].map(|step| texts[(index + step) % texts.len()]);
            assert_reads_texts_like_parley(mixed_input([text, others[0], others[1]]), options);
        }
    }
}

/// Runs are numbered within their line, so the first run of one line says
/// nothing about the first run of another.
#[test]
fn a_line_is_as_high_as_its_own_font() {
    let text = |source, text: &str, size| InlineIfcItem::TextSpan {
        source,
        text: text.to_string(),
        style: Some(style_with_size([1, 1, 1, 255], 400, size)),
    };
    let context = InlineFormattingContext::build(InlineIfcInput::new(vec![
        text(OUTER, "Large\n", 26.0),
        text(INNER, "small", 11.0),
    ]));
    let [large, small] = [OUTER, INNER].map(|source| {
        let rects = context.source_text_line_rects(source);
        rects[0].1.height
    });
    assert!(large > small * 1.4, "large={large} small={small}");
}

/// The glyph boxes and the payloads come from one walk. What is handed out
/// is not kept, and asking again reads it again.
#[test]
fn a_context_keeps_no_payload_it_handed_out() {
    let context = InlineFormattingContext::build(plain_text_input("text"));
    context.prepare_source_texts();
    let first = context.take_source_texts().take(ROOT);
    assert_eq!(first.glyphs.len(), 4);
    let kept = context.source_texts.take();
    assert!(kept.is_none());
    assert_eq!(context.take_source_texts().take(ROOT), first);
}
