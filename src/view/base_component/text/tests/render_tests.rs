use super::*;

#[test]
fn text_caret_position_uses_screen_coordinates_once() {
    let mut a = arena();
    let mut text = Text::from_content("XYZ");
    text.measure(
        LayoutConstraints {
            max_width: 120.0,
            max_height: 40.0,
            viewport_width: 300.0,
            viewport_height: 200.0,
            percent_base_width: Some(120.0),
            percent_base_height: Some(40.0),
        },
        &mut a,
    );
    text.place(
        LayoutPlacement {
            parent_x: 42.0,
            parent_y: 24.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 120.0,
            available_height: 40.0,
            viewport_width: 300.0,
            viewport_height: 200.0,
            percent_base_width: Some(120.0),
            percent_base_height: Some(40.0),
        },
        &mut a,
    );

    let snapshot = text.box_model_snapshot();
    let (x, y, _) = text
        .local_char_to_screen_position(2)
        .expect("caret position");
    assert!(
        x >= snapshot.x - 0.5 && x <= snapshot.x + snapshot.width + 0.5,
        "caret x should stay inside text bounds: x={x}, snapshot=({}, {})",
        snapshot.x,
        snapshot.width
    );
    assert!(
        y >= snapshot.y - 0.5 && y <= snapshot.y + snapshot.height + 0.5,
        "caret y should stay inside text bounds: y={y}, snapshot=({}, {})",
        snapshot.y,
        snapshot.height
    );
    assert_eq!(text.screen_position_to_local_char(x, y), Some(2));
}

#[test]
fn text_records_one_prepared_text_op_from_shaped_context() {
    let mut text = Text::new(0.0, 0.0, 92.0, 80.0, "prepared text");
    place_text_for_read_only_ifc_test(&mut text, 92.0, 120.0);

    let context = text
        .shaped_context_for_test()
        .expect("measure should install a shaped context")
        .clone();
    let op = text
        .recorded_op_for_test()
        .expect("placed Text should stage glyphs");
    assert_eq!(
        op.params.staging_input.glyphs.len(),
        context.text_pass_paint_input().glyphs.len(),
        "render must stage exactly the glyphs of the measure-shaped context"
    );
    assert_eq!(op.params.fragments[0].color, text.color.to_rgba_f32());
    assert!(
        op.params
            .staging_input
            .glyphs
            .iter()
            .all(|glyph| glyph.paint.color == crate::view::render_pass::text_pass::UNTINTED)
    );

    assert_eq!(recorded_text_op_count_for_read_only_ifc_test(text), 1);
}

#[test]
fn text_opacity_marks_paint_and_composite_without_layout() {
    let mut text = Text::new(0.0, 0.0, 92.0, 80.0, "opacity");
    text.clear_local_dirty_flags(DirtyFlags::ALL);

    text.set_opacity(0.5);

    let dirty = text.local_dirty_flags();
    assert!(dirty.contains(DirtyFlags::PAINT));
    assert!(dirty.contains(DirtyFlags::COMPOSITE));
    assert!(!dirty.intersects(DirtyFlags::LAYOUT));
}

#[test]
fn text_align_shifts_glyphs_and_caret_consistently() {
    let build_aligned = |align: crate::style::TextAlign| {
        let mut text = Text::new(0.0, 0.0, 220.0, 40.0, "align me");
        text.set_text_align(align);
        place_text_for_read_only_ifc_test(&mut text, 220.0, 120.0);
        let op = text
            .recorded_op_for_test()
            .expect("aligned Text should stage glyphs");
        let min_glyph_x = op
            .params
            .staging_input
            .glyphs
            .iter()
            .map(|glyph| glyph.paint.local_pos[0])
            .fold(f32::MAX, f32::min);
        let (caret_x, _, _) = text
            .local_char_to_screen_position(0)
            .expect("caret at first char");
        (min_glyph_x, caret_x)
    };

    let (left_glyph_x, left_caret_x) = build_aligned(crate::style::TextAlign::Left);
    let (center_glyph_x, center_caret_x) = build_aligned(crate::style::TextAlign::Center);
    let (right_glyph_x, right_caret_x) = build_aligned(crate::style::TextAlign::Right);
    assert!(center_glyph_x > left_glyph_x + 1.0, "center shifts glyphs");
    assert!(right_glyph_x > center_glyph_x + 1.0, "right shifts further");
    assert!(
        (left_caret_x - left_glyph_x).abs() < 1.0
            && (center_caret_x - center_glyph_x).abs() < 1.0
            && (right_caret_x - right_glyph_x).abs() < 1.0,
        "caret must sit on the aligned glyphs: caret=({left_caret_x},{center_caret_x},{right_caret_x}) glyphs=({left_glyph_x},{center_glyph_x},{right_glyph_x})"
    );
}

#[test]
fn text_color_change_repaints_without_reshaping() {
    let mut text = Text::new(0.0, 0.0, 200.0, 60.0, "recolor me");
    place_text_for_read_only_ifc_test(&mut text, 200.0, 60.0);
    let before = text.recorded_op_for_test().expect("recorded text");

    text.set_color(Color::rgba(200, 30, 30, 255));
    place_text_for_read_only_ifc_test(&mut text, 200.0, 60.0);
    let after = text.recorded_op_for_test().expect("recorded text");
    assert!(
        std::sync::Arc::ptr_eq(&before.params.staging_input, &after.params.staging_input),
        "the glyphs are the same in every color"
    );
    assert_ne!(before, after);
    assert_eq!(after.params.fragments[0].color, text.color.to_rgba_f32());
}
