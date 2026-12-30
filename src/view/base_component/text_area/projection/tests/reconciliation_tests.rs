use super::*;

/// After `set_content_from_external`, the projection Element's
/// `NodeKey` should be the same instance as before — proving that
/// `reconcile_existing_subtree` reused the slot rather than the
/// rebuild tearing it down.
#[test]
fn projection_node_key_preserved_across_outer_edit() {
    let (mut arena, root) = fixture_with_keyed_projection("abXYZcd");
    let kids_before = arena.children_of(root);
    assert_eq!(kids_before.len(), 1);
    let proj_key_before = kids_before[0];
    let projection_text_before = first_text_descendant(&arena, proj_key_before);

    // Outer edit: append "!". Projection range stays 2..5.
    arena.with_element_taken(root, |el, _| {
        el.as_any_mut()
            .downcast_mut::<TextArea>()
            .expect("TextArea root")
            .set_content_from_external("abXYZcd!".to_string());
    });
    relayout(&mut arena, root);

    let kids_after = arena.children_of(root);
    assert_eq!(kids_after.len(), 1);
    assert_eq!(
        kids_after[0], proj_key_before,
        "projection NodeKey should survive outer edit",
    );
    let projection_text_after = first_text_descendant(&arena, kids_after[0]);
    assert_eq!(
        projection_text_after, projection_text_before,
        "projection inner Text NodeKey should also survive",
    );
}

/// Identity-mismatched projection (different `key=`) forces a
/// fresh commit — the old projection NodeKey must NOT survive.
#[test]
fn projection_node_key_changes_when_key_mismatches() {
    // First fixture has key="counter".
    let (mut arena, root) = fixture_with_keyed_projection("abXYZcd");
    let kids_before = arena.children_of(root);
    let proj_key_before = kids_before[0];

    // Swap handler to one with key="other".
    arena.with_element_taken(root, |el, _| {
        let ta = el
            .as_any_mut()
            .downcast_mut::<TextArea>()
            .expect("TextArea root");
        ta.on_render_handler = Some(crate::ui::on_text_area_render(move |render| {
            render.atom(2..5, {
                let style = ElementStylePropSchema {
                    width: Some(Length::px(40.0)),
                    height: Some(Length::px(20.0)),
                    ..Default::default()
                };
                RsxNode::tagged(
                    "Element",
                    RsxTagDescriptor::for_tag::<crate::view::tags::Element>(),
                )
                .with_key(RsxKey::Local(0xC0AC_C0AC_0002))
                .with_prop("style", style)
                .with_child(
                    RsxNode::tagged(
                        "Text",
                        RsxTagDescriptor::for_tag::<crate::view::tags::Text>(),
                    )
                    .with_child(RsxNode::text("X")),
                )
            });
        }));
        ta.mark_content_dirty();
    });
    relayout(&mut arena, root);

    let kids_after = arena.children_of(root);
    assert_eq!(kids_after.len(), 1);
    assert_ne!(
        kids_after[0], proj_key_before,
        "key=counter → key=other: projection NodeKey must NOT survive",
    );
}

/// Two keyed projections in reverse order: identity-keyed match
/// must follow `key=` rather than position, so each projection's
/// NodeKey tracks its key across the swap.
#[test]
fn keyed_projection_reorder_preserves_state() {
    // Build a fixture with two keyed projections in order [a, b].
    let mut text_area = TextArea::new();
    text_area.content = "X1Y2Z".to_string(); // ranges 1..2 and 3..4
    text_area.font_size = 14.0;
    text_area.line_height = 1.25;
    let order: std::rc::Rc<std::cell::Cell<bool>> = std::rc::Rc::new(std::cell::Cell::new(false));
    let order_for_handler = order.clone();
    text_area.on_render_handler = Some(crate::ui::on_text_area_render(move |render| {
        let swapped = order_for_handler.get();
        let key_a = RsxKey::Local(0xA);
        let key_b = RsxKey::Local(0xB);
        let key_first = if swapped { key_b } else { key_a };
        let key_second = if swapped { key_a } else { key_b };
        render.atom(
            1..2,
            RsxNode::tagged(
                "Element",
                RsxTagDescriptor::for_tag::<crate::view::tags::Element>(),
            )
            .with_key(key_first)
            .with_prop(
                "style",
                ElementStylePropSchema {
                    width: Some(Length::px(20.0)),
                    height: Some(Length::px(20.0)),
                    ..Default::default()
                },
            ),
        );
        render.atom(
            3..4,
            RsxNode::tagged(
                "Element",
                RsxTagDescriptor::for_tag::<crate::view::tags::Element>(),
            )
            .with_key(key_second)
            .with_prop(
                "style",
                ElementStylePropSchema {
                    width: Some(Length::px(20.0)),
                    height: Some(Length::px(20.0)),
                    ..Default::default()
                },
            ),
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
    relayout(&mut arena, root);

    let kids_before = arena.children_of(root);
    assert_eq!(kids_before.len(), 2);
    let key_a_before = kids_before[0];
    let key_b_before = kids_before[1];

    // Swap.
    order.set(true);
    arena.with_element_taken(root, |el, _| {
        el.as_any_mut()
            .downcast_mut::<TextArea>()
            .expect("TextArea root")
            .mark_content_dirty();
    });
    relayout(&mut arena, root);

    let kids_after = arena.children_of(root);
    assert_eq!(kids_after, [key_b_before, key_a_before]);
}
