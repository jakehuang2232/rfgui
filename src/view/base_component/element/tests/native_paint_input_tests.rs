use super::*;
thread_local! { static REPLAYS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
pub(crate) fn note_replay() {
    REPLAYS.with(|v| v.set(v.get() + 1));
}

#[test]
fn native_shadow_capsule_tracks_raw_geometry_and_every_shadow_parameter() {
    let mut arena = new_test_arena();
    let owner = commit_element(
        &mut arena,
        Box::new(Element::new_with_id(0xbead2, 0., 0., 20., 16.)),
    );
    let mut node = arena.get_mut(owner).unwrap();
    let element = node.element.as_any_mut().downcast_mut::<Element>().unwrap();
    element.features.make_mut().box_shadows = vec![BoxShadow::default()];
    let _ = element.prepared_self_paint_record().unwrap();
    let edits: &[fn(&mut Element)] = &[
        |e| e.features.make_mut().box_shadows[0].offset_x = 2.,
        |e| e.features.make_mut().box_shadows[0].offset_y = 3.,
        |e| e.features.make_mut().box_shadows[0].blur = 4.,
        |e| e.features.make_mut().box_shadows[0].spread = 1.,
        |e| e.features.make_mut().box_shadows[0].inset = true,
        |e| {
            e.features.make_mut().box_shadows[0].color =
                crate::style::StyleColor::Srgb(Color::rgb(0, 0, 255))
        },
        |e| e.layout_state.layout_size.width = 24.,
        |e| e.layout_state.layout_position.x = -2.,
    ];
    for (index, edit) in edits.iter().enumerate() {
        edit(element); // Direct mutation deliberately bypasses dirty reporting.
        let before = REPLAYS.with(std::cell::Cell::get);
        let actual = element.prepared_self_paint_record().unwrap();
        assert_eq!(REPLAYS.with(std::cell::Cell::get), before, "edit {index}");
        element.paint_recording_inputs.borrow_mut().take();
        let fresh = element.prepared_self_paint_record().unwrap();
        assert_eq!(
            actual.payload_identity, fresh.payload_identity,
            "edit {index}"
        );
        let warm = element.prepared_self_paint_record().unwrap();
        assert!(
            std::sync::Arc::ptr_eq(&warm.shadows, &fresh.shadows),
            "edit {index}"
        );
    }
}

#[test]
fn child_mask_capsule_rechecks_geometry_order_partition_and_capability() {
    use crate::view::compositor::property_tree::PropertyTreeState;
    use crate::view::paint::{PaintRecordingContext, RetainedChildMaskPlan};
    let mut arena = new_test_arena();
    let mut element = Element::new_with_id(0xbead3, 0., 0., 100., 80.);
    element.border_radii = CornerRadii::uniform(8.);
    let owner = commit_element(&mut arena, Box::new(element));
    let first = commit_child(&mut arena, owner, Box::new(Element::new(0., 0., 10., 10.)));
    let second = commit_child(&mut arena, owner, Box::new(Element::new(0., 0., 10., 10.)));
    let context = PaintRecordingContext::default();
    let plan = |arena: &crate::view::node_arena::NodeArena, context: &PaintRecordingContext| {
        let node = arena.get(owner).unwrap();
        node.element
            .retained_child_mask_plan(arena, context)
            .unwrap()
    };
    let cold = plan(&arena, &context);
    let warm = plan(&arena, &context);
    assert_eq!(cold.in_scope_children(), &[first, second]);
    assert_eq!(
        cold.in_scope_children().as_ptr(),
        warm.in_scope_children().as_ptr()
    );

    // Direct mutations intentionally bypass setters and dirty notifications.
    {
        let mut node = arena.get_mut(owner).unwrap();
        let element = node.element.as_any_mut().downcast_mut::<Element>().unwrap();
        element.children.swap(0, 1);
    }
    let reordered = plan(&arena, &context);
    assert_eq!(reordered.in_scope_children(), &[second, first]);
    assert_ne!(
        reordered.in_scope_children().as_ptr(),
        warm.in_scope_children().as_ptr()
    );
    {
        let mut node = arena.get_mut(first).unwrap();
        let element = node.element.as_any_mut().downcast_mut::<Element>().unwrap();
        element.computed_style.position =
            std::sync::Arc::new(Position::absolute().clip(ClipMode::AnchorParent));
    }
    let partitioned = plan(&arena, &context);
    assert_eq!(partitioned.in_scope_children(), &[second]);
    assert_eq!(partitioned.overflow_children(), &[first]);
    {
        let mut node = arena.get_mut(owner).unwrap();
        let element = node.element.as_any_mut().downcast_mut::<Element>().unwrap();
        element.layout_state.layout_position.x += 4.;
        element.layout_state.layout_position.y += 2.;
    }
    let translated = plan(&arena, &context);
    let clip = |mask: &RetainedChildMaskPlan, arena: &crate::view::node_arena::NodeArena| {
        mask.child_clip(owner, PropertyTreeState::default(), arena)
    };
    assert_ne!(clip(&translated, &arena), clip(&partitioned, &arena));
    {
        let node = arena.get(owner).unwrap();
        let element = node.element.as_any().downcast_ref::<Element>().unwrap();
        element.child_mask_recording_inputs.borrow_mut().take();
    }
    let fresh = plan(&arena, &context);
    assert_eq!(clip(&translated, &arena), clip(&fresh, &arena));
    {
        let mut node = arena.get_mut(owner).unwrap();
        let element = node.element.as_any_mut().downcast_mut::<Element>().unwrap();
        element.scroll_direction = ScrollDirection::Vertical;
    }
    let node = arena.get(owner).unwrap();
    assert!(
        node.element
            .retained_child_mask_plan(&arena, &context)
            .is_none(),
        "a warm plan cannot grant scroll authority"
    );
}
