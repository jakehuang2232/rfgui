use super::*;
use crate::style::Color;
use crate::view::inline_formatting_context::{
    InlineFormattingContext, InlineIfcInput, InlineIfcItem, InlineIfcLayoutOptions,
    InlineIfcSourceId, InlineIfcStyle,
};
use crate::view::inline_text_pass_adapter::inline_ifc_glyph_to_text_pass_raster_input;

#[test]
fn snap_text_local_pos_snaps_absolute_pixel_position() {
    let fragment_origin = [10.25, 4.75];
    let local = snap_text_local_pos(fragment_origin, [3.90, 2.40]);

    assert_eq!(fragment_origin[0] + local[0], 14.0);
    assert_eq!(fragment_origin[1] + local[1], 7.0);
}

#[test]
fn text_render_snap_floors_and_absorbs_rounding_noise_below_a_pixel() {
    assert_eq!(text_render_snap(4.9), 4.0);
    assert_eq!(text_render_snap(-4.1), -5.0);
    let boundary = 13.0_f32;
    for noisy in [
        f32::from_bits(boundary.to_bits() - 1),
        boundary - 1e-3,
        boundary,
        f32::from_bits(boundary.to_bits() + 1),
    ] {
        assert_eq!(text_render_snap(noisy), boundary, "{noisy}");
    }
    // Whole-pixel moves keep glyphs rigid, across zero too.
    for value in [-0.6_f32, 0.4, 3.75] {
        assert_eq!(text_render_snap(value - 8.0), text_render_snap(value) - 8.0);
    }
}

#[test]
fn text_glyph_instance_layout_matches_shader_locations() {
    assert_eq!(std::mem::size_of::<TextGlyphInstance>(), 56);
    let attrs = text_glyph_vertex_layout();
    assert_eq!(attrs.array_stride, 56);
    assert_eq!(attrs.attributes.len(), 7);
    assert_eq!(attrs.attributes[0].offset, 0);
    assert_eq!(attrs.attributes[4].offset, 32);
    assert_eq!(attrs.attributes[6].offset, 52);
}

fn first_renderable_raster_input() -> TextPassRasterGlyphInput {
    let ifc = InlineFormattingContext::build_with_options(
        InlineIfcInput::new(vec![InlineIfcItem::TextSpan {
            source: InlineIfcSourceId(1),
            text: "Raster key".to_string(),
            style: Some(InlineIfcStyle {
                font_size: 17.0,
                line_height: 1.2,
                font_weight: 500,
                font_variant: crate::style::FontVariant::NORMAL,
                brush: Color::rgb(0, 0, 0),
                font_families: vec!["sans-serif".to_string()].into(),
                vertical_align: crate::style::VerticalAlign::Baseline,
            }),
        }]),
        InlineIfcLayoutOptions::new(Some(200.0), true),
    );
    let paint_input = ifc.text_pass_paint_input();
    let glyph = paint_input
        .glyphs
        .iter()
        .find(|glyph| paint_input.batch_of(glyph).font_data.is_some())
        .expect("test layout should produce a glyph with font data");
    inline_ifc_glyph_to_text_pass_raster_input(&paint_input, glyph)
}

#[test]
fn raster_input_key_matches_existing_text_glyph_key_fields() {
    let input = first_renderable_raster_input();
    let scale_factor = 1.75;

    let input_key = text_raster_key_for_raster_input(&input, scale_factor)
        .expect("neutral input should produce a raster key");

    assert_eq!(input_key.glyph_id, input.glyph_id);
    assert_eq!(input_key.font_size_bits, input.font_size.to_bits());
    assert_eq!(input_key.font_blob_id, input.font_data_id);
    assert_eq!(input_key.font_index, input.font_index);
    assert_eq!(
        input_key.normalized_coords_hash,
        input.normalized_coords_hash
    );
    assert_eq!(input_key.scale_factor_bits, scale_factor.to_bits());
}

#[test]
fn raster_input_rejects_stale_font_handle_identity() {
    let mut input = first_renderable_raster_input();
    input.font_data_id = input.font_data_id.wrapping_add(1);

    assert!(text_raster_key_for_raster_input(&input, 1.0).is_none());
}

#[test]
fn raster_input_uses_existing_rasterize_path() {
    let input = first_renderable_raster_input();
    let scale_factor = 1.0;
    let key = text_raster_key_for_raster_input(&input, scale_factor)
        .expect("neutral input should produce a raster key");
    let mut glyph_imager = GlyphImager::default();
    let mut raster_cache = FxHashMap::default();

    let image = rasterize_text_pass_glyph_input(
        &mut glyph_imager,
        &mut raster_cache,
        42,
        &input,
        scale_factor,
    )
    .expect("neutral input should rasterize through the existing glyph path");

    assert!(!image.data.is_empty());
    assert!(raster_cache.contains_key(&key));
}

#[test]
fn paint_input_is_separate_from_raster_key_fields() {
    let input = first_renderable_raster_input();
    let first_paint = TextPassGlyphPaintInput {
        local_pos: [1.0, 2.0],
        color: [1.0, 0.0, 0.0, 1.0],
        opacity: 0.25,
        fragment_index: 3,
    };
    let second_paint = TextPassGlyphPaintInput {
        local_pos: [8.0, 13.0],
        color: [0.0, 0.0, 1.0, 1.0],
        opacity: 0.95,
        fragment_index: 7,
    };

    let before = text_raster_key_for_raster_input(&input, 2.0)
        .expect("neutral input should produce a raster key");
    let after = text_raster_key_for_raster_input(&input, 2.0)
        .expect("paint changes are not part of raster key input");

    assert_ne!(first_paint, second_paint);
    assert_eq!(before, after);
}

#[test]
fn prepared_staging_probe_uses_existing_raster_and_instance_metadata() {
    let raster = first_renderable_raster_input();
    let scale_factor = 1.5;
    let paint = TextPassGlyphPaintInput {
        local_pos: [2.25, 7.5],
        color: [0.2, 0.4, 0.6, 1.0],
        opacity: 0.5,
        fragment_index: 11,
    };
    let input = TextPassPreparedStagingInput {
        scale_factor,
        glyphs: vec![TextPassPreparedStagingGlyphInput {
            raster: raster.clone(),
            paint,
        }],
        rules: Vec::new(),
    };

    let probe = build_text_pass_prepared_staging_probe(&input, [23.0, 29.0]);

    assert_eq!(probe.scale_factor, scale_factor);
    assert_eq!(probe.glyphs.len(), 1);
    let staged = &probe.glyphs[0];
    assert_eq!(staged.glyph_index, 0);
    assert_eq!(
        staged.raster_key,
        text_raster_key_for_raster_input(&raster, scale_factor)
    );
    assert_eq!(staged.paint, paint);
    assert!(staged.instance_size[0] >= 1.0);
    assert!(staged.instance_size[1] >= 1.0);
    assert!(matches!(
        staged.atlas_kind,
        TextPassPreparedStagingAtlasKind::Mask | TextPassPreparedStagingAtlasKind::Color
    ));
}

fn glyph_of(
    params: &mut std::sync::Arc<TextPassPreparedParams>,
) -> &mut TextPassPreparedStagingGlyphInput {
    let params = std::sync::Arc::make_mut(params);
    &mut std::sync::Arc::make_mut(&mut params.staging_input).glyphs[0]
}

fn cached_input_fixture() -> std::sync::Arc<TextPassPreparedParams> {
    std::sync::Arc::new(TextPassPreparedParams {
        staging_input: std::sync::Arc::new(TextPassPreparedStagingInput {
            scale_factor: 1.0,
            glyphs: vec![
                TextPassPreparedStagingGlyphInput {
                    raster: first_renderable_raster_input(),
                    paint: TextPassGlyphPaintInput {
                        local_pos: [1., 12.],
                        color: [1.; 4],
                        opacity: 1.,
                        fragment_index: 0,
                    },
                };
                1000
            ],
            rules: Vec::new(),
        }),
        fragments: vec![TextPassPreparedFragment {
            origin: [0.; 2],
            size: [40.; 2],
            overhang: [0.0; 3],
            color: crate::view::render_pass::text_pass::UNTINTED,
        }],
        scissor_rect: None,
        stencil_clip_id: None,
    })
}

#[test]
fn immutable_text_input_replay_skips_glyph_validation_and_hashing() {
    let mut resources = TextResources::default();
    let params = cached_input_fixture();
    let (first, cold) = crate::ui::profile_ui_work(|| resources.input_glyph_hash(&params));
    assert!(first.is_some());
    assert_eq!(cold.text_input_glyph_observations, 2000);
    resources.begin_frame();
    let (reused, warm) = crate::ui::profile_ui_work(|| resources.input_glyph_hash(&params.clone()));
    assert_eq!(first, reused);
    assert_eq!(warm.text_input_glyph_observations, 0);
    assert_ne!(
        text_glyph_cache_key(first.unwrap(), 1, 1.),
        text_glyph_cache_key(first.unwrap(), 1, 2.)
    );
    assert_ne!(
        text_glyph_cache_key(first.unwrap(), 1, 1.),
        text_glyph_cache_key(first.unwrap(), 2, 1.)
    );
}

#[test]
fn edited_text_input_revalidates_font_sources_and_rehashes_paint() {
    let mut resources = TextResources::default();
    let params = cached_input_fixture();
    let first = resources.input_glyph_hash(&params).unwrap();
    let mut changed = params.clone();
    glyph_of(&mut changed).paint.color = [0.; 4];
    assert_ne!(Some(first), resources.input_glyph_hash(&changed));
    for damage in 0..4 {
        let mut changed = params.clone();
        let glyph = glyph_of(&mut changed);
        match damage {
            0 => glyph.raster.font_data = None,
            1 => glyph.raster.font_data_id ^= 1,
            2 => glyph.raster.glyph_id = u32::MAX,
            _ => glyph.paint.fragment_index = 1,
        }
        assert!(resources.input_glyph_hash(&changed).is_none());
    }
    // No strong clone is needed for correctness: Arc::make_mut severs weak
    // identities too, rather than editing the old cached allocation in place.
    let mut sole_owner = cached_input_fixture();
    resources.input_glyph_hash(&sole_owner).unwrap();
    glyph_of(&mut sole_owner).raster.font_data = None;
    assert!(resources.input_glyph_hash(&sole_owner).is_none());
}

#[test]
fn prepared_input_cache_releases_dead_and_idle_weak_identities() {
    let mut resources = TextResources::default();
    let params = cached_input_fixture();
    resources.input_glyph_hash(&params).unwrap();
    for _ in 0..=MAX_TEXT_INPUT_UNUSED_FRAMES {
        resources.begin_frame();
    }
    assert!(resources.input_cache.is_empty());
    resources.input_glyph_hash(&params).unwrap();
    drop(params);
    resources.begin_frame();
    assert!(resources.input_cache.is_empty());
}

#[test]
fn edges_are_corrected_only_where_pixels_are_large() {
    let corrects = |scale| TextDrawUniform::new([100.0, 100.0], 0, scale).corrects_edges;
    assert_eq!([1.0, 1.5, 2.0, 3.0].map(corrects), [1, 1, 0, 0]);
    assert!(!hints_glyphs(2.0));
}
