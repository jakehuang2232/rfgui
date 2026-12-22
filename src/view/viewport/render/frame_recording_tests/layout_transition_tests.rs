use super::planned_frame::FrameRecorder;
use super::*;

fn prepared_sampled_inline_span_layout_transition() -> (NodeArena, Vec<NodeKey>) {
    let mut arena = new_test_arena();
    let mut parent = Element::new_with_id(0xe2_a180, 0.0, 0.0, 92.0, 0.0);
    let mut parent_style = Style::new();
    parent_style.insert(PropertyId::Layout, ParsedValue::Layout(Layout::Inline));
    parent_style.insert(PropertyId::Width, ParsedValue::Length(Length::px(92.0)));
    parent.apply_style(parent_style);
    let parent_key = commit_element(&mut arena, Box::new(parent));

    let mut span = Element::new_with_id(0xe2_a181, 0.0, 0.0, 0.0, 0.0);
    let mut span_style = Style::new();
    span_style.insert(PropertyId::Layout, ParsedValue::Layout(Layout::Inline));
    span_style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::hex("#bfdbfe")),
    );
    span_style.set_border(Border::uniform(Length::px(2.0), &Color::hex("#2563eb")));
    span.apply_style(span_style);
    let span_key = commit_child(&mut arena, parent_key, Box::new(span));
    commit_child(
        &mut arena,
        span_key,
        Box::new(Text::new_with_id(
            0xe2_a182,
            0.0,
            0.0,
            0.0,
            0.0,
            "alpha beta gamma delta epsilon zeta",
        )),
    );

    let (mut measure, mut place) = constraints();
    measure.max_width = 92.0;
    measure.max_height = 220.0;
    place.available_width = 92.0;
    place.available_height = 220.0;
    measure_and_place(&mut arena, parent_key, measure, place);
    {
        let mut node = arena.get_mut(span_key).unwrap();
        let span = node.element.as_any_mut().downcast_mut::<Element>().unwrap();
        assert!(
            span.inline_fragment_rects().len() >= 2,
            "fixture must exercise a wrapping inline-owned Element"
        );
        span.set_layout_transition_width(71.0);
        span.set_layout_transition_height(39.0);
        span.clear_local_dirty_flags(DirtyFlags::ALL);
    }
    arena.clear_arena_dirty_subtree(span_key, DirtyFlags::ALL);
    arena.refresh_subtree_dirty_cache(span_key);
    (arena, vec![span_key])
}

fn assert_records(label: &str, arena: &NodeArena, roots: &[NodeKey]) {
    let (properties, generations) = synced_paint_state(arena, roots);
    assert_manifests_match(label, arena, roots, &properties, &generations);
    FrameRecorder::default()
        .frame(arena, roots, &properties, &generations, 1.0)
        .assert_complete(label);
}

#[test]
fn an_element_in_a_size_transition_records() {
    let (arena, roots) = prepared_safe_leaf();
    let root = roots[0];
    {
        let mut node = arena.get_mut(root).unwrap();
        let element = node.element.as_any_mut().downcast_mut::<Element>().unwrap();
        element.set_layout_transition_width(44.0);
        element.set_layout_transition_height(26.0);
        element.clear_local_dirty_flags(DirtyFlags::ALL);
    }
    arena.clear_arena_dirty_subtree(root, DirtyFlags::ALL);
    arena.refresh_subtree_dirty_cache(root);
    let snapshot = arena.get(root).unwrap().element.box_model_snapshot();
    assert_eq!(snapshot.width.to_bits(), 44.0_f32.to_bits());
    assert_eq!(snapshot.height.to_bits(), 26.0_f32.to_bits());

    assert_records("element", &arena, &roots);
}

#[test]
fn a_wrapped_inline_element_in_a_size_transition_records() {
    let (arena, roots) = prepared_sampled_inline_span_layout_transition();
    assert_records("inline element", &arena, &roots);
}

#[test]
fn transition_relayout_keeps_resource_generation_frozen_until_next_frame_layout() {
    let pixels: Arc<[u8]> = Arc::from([10_u8, 20, 30, 255]);
    let source = ImageSource::Rgba {
        width: 1,
        height: 1,
        pixels: pixels.clone(),
    };
    let handle = image_resource::acquire_image_resource(&source);
    let asset_id = handle.asset_id();
    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(Image::new_with_id(0x4d34, source)));
    let mut viewport = Viewport::new();
    viewport.logical_width = 100.0;
    viewport.logical_height = 100.0;
    viewport.scene.node_arena = arena;
    viewport.scene.ui_root_keys = vec![root];

    viewport.run_layout_pass();
    assert_eq!(
        viewport
            .scene
            .node_arena
            .get(root)
            .unwrap()
            .element
            .measured_size(),
        (1.0, 1.0)
    );

    image_resource::replace_ready_image_for_test(
        asset_id,
        2,
        1,
        Arc::from([40_u8, 50, 60, 255, 70, 80, 90, 255]),
    );
    viewport.run_relayout_pass();
    assert_eq!(
        viewport
            .scene
            .node_arena
            .get(root)
            .unwrap()
            .element
            .measured_size(),
        (1.0, 1.0),
        "the second layout pass in one frame must keep the first frozen snapshot"
    );

    viewport.run_layout_pass();
    assert_eq!(
        viewport
            .scene
            .node_arena
            .get(root)
            .unwrap()
            .element
            .measured_size(),
        (2.0, 1.0),
        "the next frame's first layout pass must refresh the resource snapshot"
    );
}
