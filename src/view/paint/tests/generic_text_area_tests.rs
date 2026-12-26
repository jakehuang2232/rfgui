use super::*;

/// Records `roots`, each of whose property chains is complete.
fn record_generic(arena: &NodeArena, roots: &[NodeKey]) -> RecordedFrame {
    let (properties, generations) = sync_identity(arena, roots);
    for (&owner, states) in properties.states.iter() {
        for state in [states.paint, states.descendants] {
            assert!(
                properties
                    .layout_position_snapshot_chain_for(state.layout_position)
                    .is_some(),
                "position {owner:?}: {state:?}"
            );
            assert!(
                properties
                    .visual_offset_snapshot_chain_for(state.visual_offset)
                    .is_some(),
                "visual {owner:?}: {state:?}"
            );
            assert!(
                properties.clip_snapshot_for(state.clip).is_some(),
                "clip {owner:?}: {state:?}"
            );
            assert!(
                properties.scroll_snapshot_chain_for(state.scroll).is_some(),
                "scroll {owner:?}: {state:?}"
            );
        }
    }
    record_surface_dag_frame_artifact(arena, roots, &properties, &generations)
}

#[test]
fn generic_text_area_records_interactive_commands() {
    for projection in [false, true] {
        let (arena, roots, root, projected) = if projection {
            let (arena, roots, root, projection, child) =
                prepared_projection_text_area_preedit_tree(8, "中🙂", Some((0, 7)));
            let frame = arena.children_of(projection)[0];
            (arena, roots, root, Some((frame, child)))
        } else {
            let (arena, roots, root) = prepared_plain_text_area_preedit_tree(
                "complete commands",
                108.0,
                3,
                "中🙂",
                Some((0, 7)),
            );
            (arena, roots, root, None)
        };
        let artifact = record_generic(&arena, &roots);
        let mut expected = vec![(root, PaintChunkRole::TextGlyphs)];
        if let Some((frame, child)) = projected {
            expected.push((frame, PaintChunkRole::SelfDecoration));
            expected.push((child, PaintChunkRole::TextGlyphs));
        }
        expected.extend([
            (root, PaintChunkRole::TextDecoration),
            (root, PaintChunkRole::Caret),
        ]);
        assert_eq!(
            artifact
                .chunks
                .iter()
                .map(|c| (c.owner, c.id.role))
                .collect::<Vec<_>>(),
            expected
        );
        assert!(
            artifact
                .ops
                .iter()
                .any(|op| matches!(op, PaintOp::PreparedText(_)))
        );
        assert!(
            !artifact.clip_nodes.is_empty(),
            "contents clip must remain frozen"
        );
    }
}

#[test]
fn generic_text_area_selection_retains_contents_state_and_caret() {
    let (arena, roots, root) =
        prepared_plain_text_area_selection_tree("selected content", 108.0, 1, 8);
    {
        let mut node = arena.get_mut(root).unwrap();
        let text_area = node
            .element
            .as_any_mut()
            .downcast_mut::<TextArea>()
            .unwrap();
        text_area.is_focused = true;
        text_area.caret_visible = true;
        text_area.caret_blink_epoch = None;
    }
    settle_plain_text_area(&arena, root);
    let artifact = record_generic(&arena, &roots);
    assert_eq!(
        artifact
            .chunks
            .iter()
            .map(|c| c.id.role)
            .collect::<Vec<_>>(),
        vec![
            PaintChunkRole::SelectionUnderlay,
            PaintChunkRole::TextGlyphs,
            PaintChunkRole::Caret,
        ]
    );
    let (properties, _) = sync_identity(&arena, &roots);
    let contents = properties.node_state_for(root).unwrap().descendants;
    assert!(artifact.chunks.iter().all(|c| c.properties == contents));
}

#[test]
fn generic_text_area_projection_spatial_chain_matches_layout_after_internal_scroll() {
    use crate::view::frame_graph::scene::resolve::Resolver;
    use crate::view::paint::scene_recorder::recorded_frame::ArtifactProperties;
    let (mut arena, roots, root, projection, _) = prepared_projection_text_area_tree();
    for scroll in [0.0, 4.0, 0.0] {
        place_text_area_with_baked_scroll(&mut arena, root, 132.0, 8.0, [0.0, scroll]);
        let artifact = record_generic(&arena, &roots);
        let nodes = ArtifactProperties::new(&artifact);
        let mut resolver = Resolver::new(&nodes, 1.0);
        for owner in [root, projection] {
            let resolved = resolver.frame_origin(owner).unwrap();
            let snapshot = arena.get(owner).unwrap().element.box_model_snapshot();
            assert!(
                (resolved.x - snapshot.x).abs() < 0.001 && (resolved.y - snapshot.y).abs() < 0.001,
                "owner {owner:?}, internal scroll {scroll}: {resolved:?} vs ({},{})",
                snapshot.x,
                snapshot.y
            );
        }
    }
}

/// A color changes without a layout, so the boxes around the text stay.
#[test]
fn text_area_projection_shows_a_background_that_changes_alone() {
    let (mut arena, roots, root, projection, _) = prepared_projection_text_area_tree();
    let frame = arena.children_of(projection)[0];
    let color = Color::rgb(22, 163, 74);
    {
        let mut node = arena.get_mut(frame).unwrap();
        let frame = node.element.as_any_mut().downcast_mut::<Element>().unwrap();
        frame.set_background_color_value(color);
    }
    place_text_area_with_baked_scroll(&mut arena, root, 132.0, 8.0, [0.0, 0.0]);
    let artifact = record_generic(&arena, &roots);
    let fills: Vec<_> = artifact
        .ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::PreparedInlineIfcDecoration(decoration) => Some(decoration.fill.fill_color),
            _ => None,
        })
        .collect();
    assert_eq!(fills, [color.to_rgba_f32()]);
}
