use super::*;

#[test]
fn atoms_cut_the_text_around_them_into_pieces() {
    let content = concat!(
        "Fetch a long environment URL from {{API_HOST}} while the line wraps automatically\n",
        "/v1/users/{{USER_ID}}/profiles/preferences/activity/export/sessions"
    );
    let api_host = char_range_of(content, "{{API_HOST}}");
    let user_id = char_range_of(content, "{{USER_ID}}");

    let mut text_area = TextArea::new();
    text_area.content = content.to_string();
    text_area.font_size = 14.0;
    text_area.line_height = 1.25;
    text_area.multiline = true;
    text_area.auto_wrap = true;
    text_area.on_render_handler = Some(crate::ui::on_text_area_render(move |render| {
        render.atom(api_host.clone(), projection_chip_node("API_HOST", 88.0));
        render.atom(user_id.clone(), projection_chip_node("USER_ID", 72.0));
    }));

    let mut arena = crate::view::test_support::new_test_arena();
    let root = crate::view::test_support::commit_element(
        &mut arena,
        Box::new(text_area) as Box<dyn ElementTrait>,
    );
    arena.with_element_taken(root, |el, _| {
        el.as_any_mut()
            .downcast_mut::<TextArea>()
            .expect("TextArea root")
            .set_self_node_key(root);
    });
    crate::view::test_support::measure_and_place(
        &mut arena,
        root,
        LayoutConstraints {
            max_width: 168.0,
            max_height: 360.0,
            viewport_width: 168.0,
            viewport_height: 360.0,
            percent_base_width: Some(168.0),
            percent_base_height: Some(360.0),
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 168.0,
            available_height: 360.0,
            viewport_width: 168.0,
            viewport_height: 360.0,
            percent_base_width: Some(168.0),
            percent_base_height: Some(360.0),
        },
    );

    assert_eq!(
        shown_pieces(&arena, root),
        [
            "\"Fetch a long environment URL from \" 0..34",
            "atom 34..46",
            "\" while the line wraps automatically\" 46..81",
            "line break at 81",
            "\"/v1/users/\" 82..92",
            "atom 92..103",
            "\"/profiles/preferences/activity/export/sessions\" 103..149",
        ]
    );
}

#[test]
fn text_area_inline_ifc_projection_fixed_width_wrap_builds_unified_root_source() {
    let content = concat!(
        "Fetch a long environment URL from {{API_HOST}} while the line wraps automatically\n",
        "/v1/users/{{USER_ID}}/profiles/preferences/activity/export/sessions"
    );
    let api_host = char_range_of(content, "{{API_HOST}}");
    let user_id = char_range_of(content, "{{USER_ID}}");

    let mut text_area = TextArea::new();
    text_area.content = content.to_string();
    text_area.font_size = 14.0;
    text_area.line_height = 1.25;
    text_area.multiline = true;
    text_area.auto_wrap = true;
    text_area.on_render_handler = Some(crate::ui::on_text_area_render(move |render| {
        render.atom(api_host.clone(), projection_chip_node("API_HOST", 88.0));
        render.atom(user_id.clone(), projection_chip_node("USER_ID", 72.0));
    }));

    let mut arena = crate::view::test_support::new_test_arena();
    let root = crate::view::test_support::commit_element(
        &mut arena,
        Box::new(text_area) as Box<dyn ElementTrait>,
    );
    arena.with_element_taken(root, |el, _| {
        el.as_any_mut()
            .downcast_mut::<TextArea>()
            .expect("TextArea root")
            .set_self_node_key(root);
    });
    crate::view::test_support::measure_and_place(
        &mut arena,
        root,
        LayoutConstraints {
            max_width: 168.0,
            max_height: 360.0,
            viewport_width: 168.0,
            viewport_height: 360.0,
            percent_base_width: Some(168.0),
            percent_base_height: Some(360.0),
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 168.0,
            available_height: 360.0,
            viewport_width: 168.0,
            viewport_height: 360.0,
            percent_base_width: Some(168.0),
            percent_base_height: Some(360.0),
        },
    );

    let node = arena.get(root).expect("TextArea root");
    let text_area = node.element.as_any().downcast_ref::<TextArea>().unwrap();
    let package = text_area.unified_inline_ifc_render_package(&arena).unwrap();

    let kinds = |paragraph: usize| {
        let segments = &package.paragraphs[paragraph].layout.segments;
        segments
            .iter()
            .map(|segment| segment.kind)
            .collect::<Vec<_>>()
    };
    assert_eq!(package.paragraphs.len(), 2);
    for paragraph in 0..2 {
        assert_eq!(
            kinds(paragraph),
            [
                TextAreaUnifiedIfcSourceKind::TextRun,
                TextAreaUnifiedIfcSourceKind::Atom,
                TextAreaUnifiedIfcSourceKind::TextRun,
            ],
            "the text and the projections of a paragraph keep their order"
        );
    }
    assert_eq!(arena.children_of(root).len(), 2, "only the atoms are nodes");

    let atoms: Vec<_> = package
        .segments()
        .filter(|it| it.segment.kind.is_box())
        .collect();
    let ranges: Vec<_> = atoms.iter().map(|atom| atom.char_range()).collect();
    assert_eq!(
        ranges,
        [
            char_range_of(content, "{{API_HOST}}"),
            char_range_of(content, "{{USER_ID}}"),
        ],
        "projection atomic boxes must keep original TextArea char/source ranges"
    );

    assert_eq!(
        package.text(),
        concat!(
            "Fetch a long environment URL from \u{FFFC} while the line wraps automatically\n",
            "/v1/users/\u{FFFC}/profiles/preferences/activity/export/sessions"
        ),
        "projection tokens should be represented by atomic boxes, not glyph text"
    );
    for atom in atoms {
        let placements = atom.box_placement().placements;
        assert_eq!(placements.len(), 1, "an atom is in one place");
        let measured = placements[0].measurement.measured_size;
        assert!(
            measured.width > 0.0 && measured.height > 0.0,
            "projection atomic measurement should come from the laid-out projection segment"
        );
    }
}

#[test]
fn text_area_projection_tall_child_keeps_unified_ifc_geometry_height() {
    let content = "before {{TALL}} after";
    let tall_range = char_range_of(content, "{{TALL}}");
    let tall_height = 240.0;

    let mut text_area = TextArea::new();
    text_area.content = content.to_string();
    text_area.font_size = 14.0;
    text_area.line_height = 1.25;
    text_area.multiline = true;
    text_area.auto_wrap = true;
    text_area.on_render_handler = Some(crate::ui::on_text_area_render(move |render| {
        render.atom(
            tall_range.clone(),
            tall_projection_block_node(96.0, tall_height),
        );
    }));

    let mut arena = crate::view::test_support::new_test_arena();
    let root = crate::view::test_support::commit_element(
        &mut arena,
        Box::new(text_area) as Box<dyn ElementTrait>,
    );
    arena.with_element_taken(root, |el, _| {
        el.as_any_mut()
            .downcast_mut::<TextArea>()
            .expect("TextArea root")
            .set_self_node_key(root);
    });
    crate::view::test_support::measure_and_place(
        &mut arena,
        root,
        LayoutConstraints {
            max_width: 180.0,
            max_height: 2_000.0,
            viewport_width: 180.0,
            viewport_height: 2_000.0,
            percent_base_width: Some(180.0),
            percent_base_height: Some(2_000.0),
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 180.0,
            available_height: 2_000.0,
            viewport_width: 180.0,
            viewport_height: 2_000.0,
            percent_base_width: Some(180.0),
            percent_base_height: Some(2_000.0),
        },
    );

    let node = arena.get(root).expect("TextArea root");
    let text_area = node.element.as_any().downcast_ref::<TextArea>().unwrap();
    let package = text_area.unified_inline_ifc_render_package(&arena).unwrap();
    let projection_segment = package
        .segments()
        .find(|it| it.segment.kind.is_box())
        .expect("projection source segment");
    let atomic_package = projection_segment.box_placement();
    let placement = atomic_package
        .placements
        .first()
        .expect("projection child should have an atomic placement");
    let projection_snapshot = arena
        .with_element_taken_ref(projection_segment.child_key.unwrap(), |child, _| {
            child.box_model_snapshot()
        })
        .expect("projection child snapshot");
    let content_size = package.content_size();

    assert!(
        placement.measurement.measured_size.height >= tall_height - 0.01,
        "atomic measurement should keep the tall projection height: measured={}",
        placement.measurement.measured_size.height
    );
    assert!(
        placement.rect.height >= tall_height - 0.01,
        "atomic placement rect should keep the tall projection height: rect={}",
        placement.rect.height
    );
    assert!(
        projection_snapshot.height >= tall_height - 0.01,
        "projection snapshot should keep the tall child height: snapshot={projection_snapshot:?}"
    );
    assert!(
        content_size.height >= tall_height - 0.01,
        "TextArea unified IFC content size should include tall projection height: content_size={content_size:?}"
    );
}
