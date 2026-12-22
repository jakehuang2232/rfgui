use super::*;
use crate::view::frame_graph::scene::view::View;
use crate::view::paint::RETAINED_CHILD_MASK_SLOT;
use crate::view::paint::tests::placed::with_placed_chunks;
use crate::view::paint::tests::scene_tests::frames::PlannedScene;

#[test]
fn scenes_record_in_paint_order_and_get_targets_as_large_as_they_show() {
    for scene in Scene::ALL {
        let fixture = fixture(scene);
        let artifact = record(&fixture);
        // Masks draw no color of their own.
        let painting = artifact.chunks.iter().filter(|chunk| {
            !chunk.op_range.is_empty() && chunk.id.slot != RETAINED_CHILD_MASK_SLOT
        });
        let painting: Vec<_> = painting.map(|chunk| chunk.owner).collect();
        assert_eq!(painting, fixture.paint_owners, "{scene:?}");
        for dpr in [1, 2] {
            let view = View {
                scale: dpr as f32,
                host_offset: [0.0; 2],
                incoming_scissor: None,
                target_size: EXTENT.map(|side| side * dpr),
                max_texture_dimension: 8192,
            };
            let mut planned = PlannedScene::default();
            let (_, targets) = planned.update(&artifact, &view);
            assert_eq!(targets.unpaired_masks, [], "{scene:?}");
            assert_eq!(targets.dead, [], "{scene:?}");
            let shown = match scene {
                Scene::Scale
                | Scene::NegativeOrigin
                | Scene::NegativeOriginContent
                | Scene::NegativeOriginVerticalContent => 2,
                Scene::QuarterTurn | Scene::ObliqueTurn => 1,
                _ => continue,
            };
            let sizes: Vec<_> = targets.targets.iter().map(|it| it.raster.size).collect();
            assert_eq!(
                sizes,
                [[20, 16].map(|side| side * dpr * shown)],
                "{scene:?}"
            );
        }
    }
}

#[test]
fn decorated_inline_cross_feature_records_fragments_and_glyphs() {
    let f = fixture(Scene::DecoratedInlineClip);
    let artifact = with_placed_chunks(record(&f), 1.0);
    let decorations = artifact
        .ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::PreparedInlineIfcDecoration(d) => Some(d),
            _ => None,
        })
        .collect::<Vec<_>>();
    // Inline padding expands the fragment above its line box (y=8, while
    // the scrollport starts at y=16), so its top border is clipped away.
    // Use the first fragment's left border/padding, both inside the clip.
    let first = decorations.first().unwrap();
    assert_eq!(first.fill.position, [16.0, 8.0]);
    assert_eq!(first.fill.border_widths, [6.0, 0.0, 6.0, 6.0]);
    assert!(first.fill.size[1] > 12.0);
    assert!(
        decorations
            .iter()
            .any(|d| d.fill.position[1] >= 52.0 && d.fill.size[0] > 12.0),
        "bottom clear probe must cover real inline content beyond the scrollport"
    );
    assert!(
        artifact
            .ops
            .iter()
            .any(|op| matches!(op, PaintOp::PreparedText(_)))
    );
    assert!(
        artifact
            .ops
            .iter()
            .filter(|op| matches!(op, PaintOp::PreparedInlineIfcDecoration(_)))
            .count()
            >= 2
    );
}
