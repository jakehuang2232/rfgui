use super::*;
use crate::view::inline_formatting_context::{
    InlineFormattingContext, InlineIfcInput, InlineIfcItem, InlineIfcSourceId,
};
use crate::view::inline_text_pass_adapter::inline_ifc_paint_input_to_text_pass_staging_input;
use std::cell::Cell;

thread_local! { static CONSTRUCTIONS: Cell<usize> = const { Cell::new(0) }; }
pub(super) fn note_construction() {
    CONSTRUCTIONS.with(|n| n.set(n.get() + 1));
}
fn params() -> TextPassPreparedParams {
    let context =
        InlineFormattingContext::build(InlineIfcInput::new(vec![InlineIfcItem::TextSpan {
            source: InlineIfcSourceId(7),
            text: "Text 預檢".into(),
            style: None,
        }]));
    let input = context.text_pass_paint_input();
    assert!(!input.glyphs.is_empty());
    TextPassPreparedParams {
        staging_input: inline_ifc_paint_input_to_text_pass_staging_input(&input, 0.65, 0, 2.0)
            .into(),
        fragments: vec![TextPassPreparedFragment {
            origin: [3.25, 5.5],
            size: [120.0, 40.0],
            overhang: [0.0; 3],
            color: crate::view::render_pass::text_pass::UNTINTED,
        }],
        scissor_rect: None,
        stencil_clip_id: None,
    }
}

#[test]
fn text_identity_recheck_detects_valid_payload_changes_and_lengths() {
    type Mutation = (&'static str, fn(&mut TextPassPreparedParams));
    fn glyphs(params: &mut TextPassPreparedParams) -> &mut TextPassPreparedStagingInput {
        Arc::make_mut(&mut params.staging_input)
    }
    let mutations: &[Mutation] = &[
        ("scale", |p| glyphs(p).scale_factor = 1.0),
        ("glyph id", |p| glyphs(p).glyphs[0].raster.glyph_id ^= 1),
        ("font size", |p| glyphs(p).glyphs[0].raster.font_size += 1.0),
        ("variation", |p| {
            glyphs(p).glyphs[0].raster.normalized_coords_hash ^= 1
        }),
        ("color", |p| glyphs(p).glyphs[0].paint.color[0] = 0.25),
        ("opacity", |p| glyphs(p).glyphs[0].paint.opacity = 0.25),
        ("position", |p| {
            glyphs(p).glyphs[0].paint.local_pos[0] += 1.0;
        }),
        ("fragment size", |p| p.fragments[0].size[0] += 1.0),
        ("fragment overhang", |p| p.fragments[0].overhang[1] += 1.0),
        ("fragment color", |p| p.fragments[0].color[0] = 0.25),
        ("extra fragment", |p| p.fragments.push(p.fragments[0])),
        ("extra glyph", |p| {
            let glyph = glyphs(p).glyphs[0].clone();
            glyphs(p).glyphs.push(glyph);
        }),
        ("scissor", |p| p.scissor_rect = Some([0, 0, 20, 20])),
        ("stencil", |p| p.stencil_clip_id = Some(1)),
    ];
    let op = PreparedTextOp::new(params()).unwrap();
    for &(label, mutate) in mutations {
        let mut changed = op.clone();
        mutate(Arc::make_mut(&mut changed.params));
        let changed = PreparedTextOp::new(changed.params).expect(label);
        assert!(changed != op, "{label}");
    }
    assert!(PreparedTextOp::new(params()).unwrap() == op);
    let mut zero_scissor = op.clone();
    Arc::make_mut(&mut zero_scissor.params).scissor_rect = Some([0, 0, 0, 20]);
    assert!(PreparedTextOp::new(zero_scissor.params).is_none());
}

/// A text is kept in viewport coordinates, in those of its layout frame and
/// as the identity of its chunk: they hold one copy of its glyphs.
#[test]
fn a_text_moved_to_other_coordinates_shares_its_glyphs() {
    let op = PreparedTextOp::new(params()).unwrap();
    let mut moved = op.clone();
    moved.translate([-3.25, 7.0]).expect("translates");
    let glyphs = &op.params.staging_input;
    assert!(Arc::ptr_eq(&moved.params.staging_input, glyphs));
    assert!(Arc::ptr_eq(&moved.frozen_identity().glyphs, glyphs));
    assert_eq!(moved.params.fragments[0].origin, [0.0, 12.5]);
    assert!(moved != op);
    moved.translate([f32::MAX, 0.0]).expect("translates");
    assert!(moved.translate([f32::MAX, 0.0]).is_none());
}
