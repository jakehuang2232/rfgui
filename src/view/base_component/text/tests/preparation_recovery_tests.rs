use super::*;

#[test]
fn missing_standalone_preparation_recovers_without_an_edit_or_constraint_change() {
    let mut text = Text::new_with_id(0xc001, 0.0, 0.0, 180.0, 32.0, "unchanged text");
    place_text_for_read_only_ifc_test(&mut text, 200.0, 80.0);
    text.clear_local_dirty_flags(DirtyFlags::ALL);
    let original = text.shaped_context.clone().unwrap();
    let signature = text.retained_paint_signature();
    let size = text.measured_size();
    text.clear_prepared_standalone_text_for_test();
    assert!(text.local_dirty_flags().intersects(DirtyFlags::LAYOUT));
    // Clearing explicit flags cannot conceal the missing preparation.
    text.clear_local_dirty_flags(DirtyFlags::ALL);
    assert!(text.local_dirty_flags().intersects(DirtyFlags::LAYOUT));
    place_text_for_read_only_ifc_test(&mut text, 200.0, 80.0);
    assert!(std::sync::Arc::ptr_eq(
        &original,
        text.shaped_context.as_ref().unwrap()
    ));
    assert_eq!(text.measured_size(), size);
    assert_eq!(text.retained_paint_signature(), signature);
    assert!(!text.local_dirty_flags().intersects(DirtyFlags::LAYOUT));
    assert_eq!(recorded_text_op_count_for_read_only_ifc_test(text), 1);
}

#[test]
fn placing_a_text_again_where_it_is_does_nothing_and_prepares_no_glyphs() {
    let mut text = Text::new_with_id(0xc002, 0.0, 0.0, 180.0, 32.0, "warm");
    place_text_for_read_only_ifc_test(&mut text, 200.0, 80.0);
    text.clear_local_dirty_flags(DirtyFlags::ALL);
    let context = text.shaped_context.clone().unwrap();
    place_text_for_read_only_ifc_test(&mut text, 200.0, 80.0);
    assert!(std::sync::Arc::ptr_eq(
        &context,
        text.shaped_context.as_ref().unwrap()
    ));
    assert!(text.local_dirty_flags().is_empty());
    assert!(!text.was_placed());
    assert!(!context.holds_derived_caches_for_test());
}

/// None of these changes the placement the parent gives.
#[test]
fn a_text_placed_where_it_was_takes_a_changed_size_or_position() {
    let mut arena = arena();
    let mut text = Text::from_content("wraps over a few lines when narrow");
    place_text_for_read_only_ifc_test(&mut text, 400.0, 300.0);
    let placement = text.last_layout_placement.unwrap();
    let mut placed = |text: &mut Text| {
        text.place(placement, &mut arena);
        text.layout_state.layout_size
    };
    let line = placed(&mut text);
    assert!(text.only_moves_by(5.0, 0.0));
    text.set_layout_width(120.0);
    assert!(!text.only_moves_by(5.0, 0.0));
    assert_eq!(placed(&mut text).width, 120.0);
    text.set_layout_height(90.0);
    assert_eq!(placed(&mut text).height, 90.0);

    let narrow = LayoutConstraints {
        max_width: 60.0,
        percent_base_width: Some(60.0),
        ..text.last_layout_constraints.unwrap()
    };
    text.measure(narrow, &mut crate::view::test_support::new_test_arena());
    let wrapped = placed(&mut text);
    assert!(wrapped.width <= 60.0 && wrapped.height > line.height);

    let owned = crate::ui::Rect {
        x: 7.0,
        y: 9.0,
        width: 30.0,
        height: 10.0,
    };
    text.place_as_inline_ifc_owned_box(owned);
    assert_eq!(placed(&mut text).height, wrapped.height);
    assert_eq!(text.layout_state.layout_position.x, 0.0);
}
