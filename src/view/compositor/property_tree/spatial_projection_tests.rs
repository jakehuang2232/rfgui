use super::*;

use crate::style::{
    Anchor, AnchorName, Layout, Length, Padding, ParsedValue, Position, PropertyId, Scale,
    ScrollDirection, Style, Transform, TransformOrigin, Transition, TransitionProperty,
    Transitions,
};
use crate::view::base_component::{Element, LayoutConstraints, LayoutPlacement};
use crate::view::frame_graph::scene::resolve::Resolver;
use crate::view::frame_graph::scene::resolve::error::ResolveError;
use crate::view::test_support::{
    commit_child, commit_element, get_element_mut, measure_and_place, new_test_arena,
};

fn constraints() -> LayoutConstraints {
    LayoutConstraints {
        max_width: 400.0,
        max_height: 300.0,
        viewport_width: 400.0,
        viewport_height: 300.0,
        percent_base_width: Some(400.0),
        percent_base_height: Some(300.0),
    }
}

fn placement() -> LayoutPlacement {
    LayoutPlacement {
        parent_x: 0.0,
        parent_y: 0.0,
        visual_offset_x: 0.0,
        visual_offset_y: 0.0,
        available_width: 400.0,
        available_height: 300.0,
        viewport_width: 400.0,
        viewport_height: 300.0,
        percent_base_width: Some(400.0),
        percent_base_height: Some(300.0),
    }
}

fn transformed_element(id: u64, x: f32, y: f32, width: f32, height: f32) -> Element {
    let mut element = Element::new_with_id(id, x, y, width, height);
    let mut style = Style::new();
    style.set_transform(Transform::new([Scale::uniform(1.25)]));
    style.set_transform_origin(TransformOrigin::px(7.0, 11.0));
    element.apply_style(style);
    element
}

fn matrix_bits(matrix: Mat4) -> [u32; 16] {
    matrix.to_cols_array().map(f32::to_bits)
}

/// Where drawing puts the owner's transform, and the origin of its frame.
fn viewport_transform(trees: &PropertyTrees, owner: NodeKey) -> Mat4 {
    let mut resolver = Resolver::new(trees, 1.0);
    resolver.transform(TransformNodeId(owner)).unwrap().matrix
}

fn viewport_origin(trees: &PropertyTrees, owner: NodeKey) -> [u32; 2] {
    let mut resolver = Resolver::new(trees, 1.0);
    let origin = resolver.frame_origin(owner).unwrap();
    origin.to_array().map(f32::to_bits)
}

fn projection_scroll_node(owner: NodeKey, offset: Vec2) -> ScrollNode {
    ScrollNode {
        owner,
        parent: None,
        offset,
        configured_axis: ScrollAxisSnapshot::Vertical,
        viewport: Rect {
            x: 0.0,
            y: 0.0,
            width: 180.0,
            height: 100.0,
        },
        content_size: Size {
            width: 180.0,
            height: 300.0,
        },
        layout_content_bounds_at_zero: Rect {
            x: 0.0,
            y: 0.0,
            width: 180.0,
            height: 300.0,
        },
        scrollbar_overlay: ScrollbarOverlayWitness {
            vertical_track: None,
            vertical_thumb: None,
            horizontal_track: None,
            horizontal_thumb: None,
            interaction: crate::view::base_component::ScrollbarInteractionWitness {
                hovered: false,
                dragging_axis: None,
                has_interaction_timestamp: false,
            },
            paint_state: ScrollbarPaintStateWitness::NotPaintable,
            sampled_alpha: 0.0,
            shadow_blur_radius: 0.0,
        },
        generation: 1,
    }
}

#[test]
fn transition_visual_offset_changes_only_the_composite_spatial_edge() {
    let mut element = transformed_element(0xb1a0, 40.0, 30.0, 80.0, 50.0);
    let mut style = Style::new();
    style.insert(
        PropertyId::Transition,
        ParsedValue::Transition(Transitions::single(Transition::new(
            TransitionProperty::PositionX,
            200,
        ))),
    );
    element.apply_style(style);

    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(element));
    measure_and_place(&mut arena, root, constraints(), placement());

    let mut trees = PropertyTrees::default();
    trees.sync(&arena, &[root]);
    let transform_id = TransformNodeId(root);
    let position_id = LayoutPositionNodeId(root);
    let visual_id = VisualOffsetNodeId(root);
    let first_transform = trees.transforms[&transform_id];
    let first_matrix = viewport_transform(&trees, root);
    let first_position = trees.layout_positions[&position_id];
    let first_visual = trees.visual_offsets[&visual_id];

    get_element_mut::<Element>(&arena, root).set_layout_transition_x(18.0);
    measure_and_place(&mut arena, root, constraints(), placement());
    trees.sync(&arena, &[root]);

    let next_transform = trees.transforms[&transform_id];
    let next_position = trees.layout_positions[&position_id];
    let next_visual = trees.visual_offsets[&visual_id];
    assert_eq!(
        next_position.generation, first_position.generation,
        "transition animation must not dirty scroll-zero layout placement",
    );
    assert_eq!(
        next_position.translation_at_scroll_zero,
        first_position.translation_at_scroll_zero,
    );
    assert!(next_visual.generation > first_visual.generation);
    assert_eq!(next_visual.offset, Vec2::new(18.0, 0.0));
    assert_eq!(
        next_transform.local_generation, first_transform.local_generation,
        "composition-only visual motion must preserve local transform identity",
    );
    assert_eq!(
        matrix_bits(next_transform.local_matrix),
        matrix_bits(first_transform.local_matrix),
    );
    assert_eq!(
        next_transform.local_origin.to_array().map(f32::to_bits),
        first_transform.local_origin.to_array().map(f32::to_bits),
    );
    assert_ne!(
        matrix_bits(viewport_transform(&trees, root)),
        matrix_bits(first_matrix),
        "the drawn matrix follows the animation",
    );
}

#[test]
fn scroll_changes_viewport_projection_without_dirtying_the_child_layout_edge() {
    let mut root_element = Element::new_with_id(0xb1b0, 0.0, 0.0, 160.0, 90.0);
    let mut root_style = Style::new();
    root_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    root_style.insert(
        PropertyId::ScrollDirection,
        ParsedValue::ScrollDirection(ScrollDirection::Vertical),
    );
    root_style.set_padding(Padding::new().left(Length::px(9.0)).top(Length::px(70.0)));
    root_element.apply_style(root_style);

    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(root_element));
    let child = commit_child(
        &mut arena,
        root,
        Box::new(transformed_element(0xb1b1, 0.0, 0.0, 120.0, 180.0)),
    );
    measure_and_place(&mut arena, root, constraints(), placement());

    let source_spatial = arena
        .get(child)
        .expect("child")
        .element
        .compositor_spatial_placement_snapshot()
        .expect("child spatial placement");
    assert_eq!(
        source_spatial.reference(),
        SpatialPositionReferenceSnapshot::LayoutParent(None),
    );

    let mut trees = PropertyTrees::default();
    trees.sync(&arena, &[root]);
    trees
        .scrolls
        .insert(ScrollNodeId(root), projection_scroll_node(root, Vec2::ZERO));
    let position_id = LayoutPositionNodeId(child);
    let transform_id = TransformNodeId(child);
    let first_position = trees.layout_positions[&position_id];
    assert_eq!(
        first_position.reference,
        SpatialPositionReference::LayoutParent(Some(root)),
    );
    let first_transform = trees.transforms[&transform_id];
    let first_matrix = viewport_transform(&trees, child);

    arena
        .get_mut(root)
        .expect("scroll root")
        .element
        .set_scroll_offset((0.0, 24.0));
    measure_and_place(&mut arena, root, constraints(), placement());
    trees.sync(&arena, &[root]);
    trees.scrolls.insert(
        ScrollNodeId(root),
        projection_scroll_node(root, Vec2::new(0.0, 24.0)),
    );

    let next_position = trees.layout_positions[&position_id];
    let next_transform = trees.transforms[&transform_id];
    assert_eq!(next_position.generation, first_position.generation);
    assert_eq!(
        next_position.translation_at_scroll_zero, first_position.translation_at_scroll_zero,
        "the edge must come from the pre-scroll relative target, not layout_flow_position",
    );
    assert_eq!(
        next_transform.local_generation,
        first_transform.local_generation,
    );
    assert_ne!(
        matrix_bits(viewport_transform(&trees, child)),
        matrix_bits(first_matrix),
    );
}

#[test]
fn local_transform_composes_after_layout_and_visual_position() {
    let mut element = transformed_element(0xb1c0, 25.0, 35.0, 80.0, 50.0);
    let mut style = Style::new();
    style.insert(
        PropertyId::Transition,
        ParsedValue::Transition(Transitions::single(Transition::new(
            TransitionProperty::Position,
            200,
        ))),
    );
    element.apply_style(style);

    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(element));
    measure_and_place(&mut arena, root, constraints(), placement());
    get_element_mut::<Element>(&arena, root).set_layout_transition_x(13.0);
    measure_and_place(&mut arena, root, constraints(), placement());

    let mut trees = PropertyTrees::default();
    trees.sync(&arena, &[root]);
    let transform = trees.transforms[&TransformNodeId(root)];
    let placed = arena.get(root).expect("root").element.box_model_snapshot();
    let origin_world = glam::Vec3::new(
        placed.x + transform.local_origin.x,
        placed.y + transform.local_origin.y,
        transform.local_origin.z,
    );
    let recomposed = crate::view::base_component::compose_transform_about_origin(
        transform.local_matrix,
        origin_world,
    );
    assert_eq!(
        matrix_bits(recomposed),
        matrix_bits(viewport_transform(&trees, root)),
        "visual position is applied after layout placement and before transform conjugation",
    );

    let mut viewport_child = transformed_element(0xb1c1, 0.0, 0.0, 30.0, 20.0);
    let mut viewport_style = Style::new();
    viewport_style.insert(
        PropertyId::Position,
        ParsedValue::position(
            Position::absolute()
                .anchor(Anchor::Viewport)
                .left(Length::px(12.0))
                .top(Length::px(14.0)),
        ),
    );
    viewport_child.apply_style(viewport_style);
    let child = commit_child(&mut arena, root, Box::new(viewport_child));
    measure_and_place(&mut arena, root, constraints(), placement());
    trees.sync(&arena, &[root]);
    assert_eq!(
        trees.layout_positions[&LayoutPositionNodeId(child)].reference,
        SpatialPositionReference::Viewport,
    );
    assert_eq!(
        trees.visual_offsets[&VisualOffsetNodeId(child)].parent,
        Some(VisualOffsetNodeId(root)),
        "viewport layout anchoring must not erase arena-parent visual inheritance",
    );
    assert_eq!(
        viewport_origin(&trees, child),
        [25.0_f32, 14.0].map(f32::to_bits),
        "the viewport anchor replaces the layout position, not the inherited offset",
    );
}

#[test]
fn spatial_snapshots_are_bitwise_and_chains_are_transitively_complete() {
    let mut root_element = transformed_element(0xb1e0, 0.0, 0.0, 180.0, 100.0);
    let mut root_style = Style::new();
    root_style.set_transform(Transform::new([Scale::uniform(1.1)]));
    root_style.insert(
        PropertyId::ScrollDirection,
        ParsedValue::ScrollDirection(ScrollDirection::Vertical),
    );
    root_element.apply_style(root_style);

    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(root_element));
    let child = commit_child(
        &mut arena,
        root,
        Box::new(transformed_element(0xb1e1, 5.0, 6.0, 80.0, 140.0)),
    );
    let grandchild = commit_child(
        &mut arena,
        child,
        Box::new(Element::new_with_id(0xb1e2, 2.0, 3.0, 20.0, 20.0)),
    );
    measure_and_place(&mut arena, root, constraints(), placement());
    get_element_mut::<Element>(&arena, root)
        .layout_state
        .content_size
        .height = 300.0;

    let mut trees = PropertyTrees::default();
    trees.sync(&arena, &[root]);
    trees
        .scrolls
        .insert(ScrollNodeId(root), projection_scroll_node(root, Vec2::ZERO));
    let state = trees.states[&grandchild].paint;
    assert_eq!(
        trees
            .transform_snapshot_chain_for(state.transform)
            .unwrap_or_else(|| {
                panic!(
                    "transform snapshot chain: {:?}",
                    trees.spatial_validation_errors
                )
            })
            .iter()
            .map(|snapshot| snapshot.id)
            .collect::<Vec<_>>(),
        vec![TransformNodeId(child), TransformNodeId(root)],
    );
    assert_eq!(
        trees
            .layout_position_snapshot_chain_for(state.layout_position)
            .expect("layout-position snapshot chain")
            .len(),
        3,
    );
    assert_eq!(
        trees
            .visual_offset_snapshot_chain_for(state.visual_offset)
            .expect("visual-offset snapshot chain")
            .len(),
        3,
    );
    let position = trees
        .layout_position_snapshot_for(LayoutPositionNodeId(grandchild))
        .expect("layout-position snapshot");
    let mut negative_zero_position = position;
    negative_zero_position.translation_at_scroll_zero.x = -0.0;
    let mut positive_zero_position = position;
    positive_zero_position.translation_at_scroll_zero.x = 0.0;
    assert_ne!(positive_zero_position, negative_zero_position);

    let transform = trees
        .transform_snapshot_for(TransformNodeId(child))
        .expect("transform snapshot");
    let mut negative_zero_transform = transform;
    negative_zero_transform.local_origin.z = -0.0;
    let mut positive_zero_transform = transform;
    positive_zero_transform.local_origin.z = 0.0;
    assert_ne!(positive_zero_transform, negative_zero_transform);
}

#[test]
fn resolved_origins_match_where_layout_put_the_owners() {
    let mut root_element = transformed_element(0xb1f0, 20.0, 18.0, 180.0, 100.0);
    let mut root_style = Style::new();
    root_style.set_transform(Transform::new([Scale::uniform(1.1)]));
    root_style.set_padding(Padding::new().left(Length::px(17.0)).top(Length::px(78.0)));
    root_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    root_style.insert(
        PropertyId::ScrollDirection,
        ParsedValue::ScrollDirection(ScrollDirection::Vertical),
    );
    root_style.insert(
        PropertyId::Transition,
        ParsedValue::Transition(Transitions::single(Transition::new(
            TransitionProperty::PositionX,
            200,
        ))),
    );
    root_element.apply_style(root_style);

    let mut child_element = transformed_element(0xb1f1, 0.0, 0.0, 120.0, 180.0);
    let mut child_style = Style::new();
    child_style.insert(
        PropertyId::Transition,
        ParsedValue::Transition(Transitions::single(Transition::new(
            TransitionProperty::PositionY,
            200,
        ))),
    );
    child_element.apply_style(child_style);

    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(root_element));
    let child = commit_child(&mut arena, root, Box::new(child_element));
    measure_and_place(&mut arena, root, constraints(), placement());
    get_element_mut::<Element>(&arena, root).set_layout_transition_x(6.0);
    get_element_mut::<Element>(&arena, child).set_layout_transition_y(4.0);
    arena
        .get_mut(root)
        .expect("scroll root")
        .element
        .set_scroll_offset((0.0, 24.0));
    measure_and_place(&mut arena, root, constraints(), placement());

    let mut trees = PropertyTrees::default();
    trees.sync(&arena, &[root]);
    trees.scrolls.insert(
        ScrollNodeId(root),
        projection_scroll_node(root, Vec2::new(0.0, 24.0)),
    );
    assert_eq!(
        trees.layout_positions[&LayoutPositionNodeId(root)].child_reference_offset_at_scroll_zero,
        Vec2::new(17.0, 78.0),
        "the parent content reference must be frozen explicitly",
    );
    for owner in [root, child] {
        let node = arena.get(owner).expect("owner");
        let element = node.element.as_any().downcast_ref::<Element>();
        let position = element.expect("Element").layout_state.layout_position;
        let [dx, dy] = arena.viewport_offset(owner);
        assert_eq!(
            viewport_origin(&trees, owner),
            [(position.x + dx).to_bits(), (position.y + dy).to_bits()],
        );
    }
}

#[test]
fn a_broken_spatial_edge_leaves_the_transform_unresolved() {
    let mut arena = new_test_arena();
    let root = commit_element(
        &mut arena,
        Box::new(transformed_element(0xb200, 0.0, 0.0, 80.0, 50.0)),
    );
    let child = commit_child(
        &mut arena,
        root,
        Box::new(transformed_element(0xb201, 3.0, 4.0, 30.0, 20.0)),
    );
    measure_and_place(&mut arena, root, constraints(), placement());
    let resolve = |damage: &dyn Fn(&mut PropertyTrees)| {
        let mut trees = PropertyTrees::default();
        trees.sync(&arena, &[root]);
        damage(&mut trees);
        let mut resolver = Resolver::new(&trees, 1.0);
        resolver.transform(TransformNodeId(child)).err()
    };

    assert_eq!(resolve(&|_| {}), None);
    assert_eq!(
        resolve(&|trees| {
            trees.layout_positions.remove(&LayoutPositionNodeId(root));
        }),
        Some(ResolveError::Missing(LayoutPositionNodeId(root).into())),
    );
    assert_eq!(
        resolve(&|trees| {
            let id = LayoutPositionNodeId(child);
            let mut position = trees.layout_positions[&id];
            position.reference_scroll = Some(ScrollNodeId(root));
            trees.layout_positions.insert(id, position);
        }),
        Some(ResolveError::Missing(ScrollNodeId(root).into())),
    );
    assert!(matches!(
        resolve(&|trees| {
            let id = VisualOffsetNodeId(root);
            let mut visual = trees.visual_offsets[&id];
            visual.parent = Some(VisualOffsetNodeId(child));
            trees.visual_offsets.insert(id, visual);
        }),
        Some(ResolveError::Cyclic(_)),
    ));
}

#[test]
fn named_anchor_projection_uses_canonical_reference_edge() {
    let mut root_element = Element::new_with_id(0xb300, 0.0, 0.0, 400.0, 300.0);
    let mut root_style = Style::new();
    root_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    root_element.apply_style(root_style);

    let mut anchor_element = Element::new_with_id(0xb301, 0.0, 0.0, 40.0, 20.0);
    let mut anchor_style = Style::new();
    anchor_style.insert(
        PropertyId::Position,
        ParsedValue::position(
            Position::absolute()
                .left(Length::px(120.0))
                .top(Length::px(30.0)),
        ),
    );
    anchor_element.apply_style(anchor_style);
    anchor_element.set_anchor_name(Some(AnchorName::new("stage-c-anchor")));

    let mut child_element = transformed_element(0xb302, 0.0, 0.0, 30.0, 20.0);
    let mut child_style = Style::new();
    child_style.insert(
        PropertyId::Position,
        ParsedValue::position(
            Position::absolute()
                .anchor("stage-c-anchor")
                .left(Length::px(7.0))
                .top(Length::px(9.0)),
        ),
    );
    child_element.apply_style(child_style);

    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(root_element));
    let anchor = commit_child(&mut arena, root, Box::new(anchor_element));
    let child = commit_child(&mut arena, root, Box::new(child_element));
    measure_and_place(&mut arena, root, constraints(), placement());

    let mut trees = PropertyTrees::default();
    trees.sync(&arena, &[root]);
    assert!(
        trees.spatial_validation_errors.is_empty(),
        "canonical named-anchor projection: {:?}",
        trees.spatial_validation_errors,
    );
    let child_position = trees
        .layout_position_snapshot_for(LayoutPositionNodeId(child))
        .expect("anchored child position snapshot");
    assert_eq!(
        child_position.reference,
        SpatialPositionReference::Anchor(anchor),
    );
    assert_eq!(
        child_position
            .translation_at_scroll_zero
            .to_array()
            .map(f32::to_bits),
        [7.0_f32.to_bits(), 9.0_f32.to_bits()],
    );
    assert_eq!(
        viewport_origin(&trees, child),
        [127.0_f32, 39.0].map(f32::to_bits),
    );

    for (owner, offset) in [(anchor, Vec2::new(5.0, -3.0)), (root, Vec2::new(10.0, 0.0))] {
        let id = VisualOffsetNodeId(owner);
        let mut visual = trees.visual_offsets[&id];
        visual.offset = offset;
        trees.visual_offsets.insert(id, visual);
    }
    assert_eq!(
        viewport_origin(&trees, child),
        [152.0_f32, 36.0].map(f32::to_bits),
        "the shared root offset counts through both the anchor and the owner",
    );
}
