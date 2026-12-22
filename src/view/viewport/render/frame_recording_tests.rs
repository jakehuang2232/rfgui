use crate::style::{
    Border, ClipMode, Color, Layout, Length, ParsedValue, Position, PropertyId, ScrollDirection,
    Style, Transform, Translate,
};
use crate::view::base_component::{
    DirtyFlags, Element, ElementTrait, Image, LayoutConstraints, LayoutPlacement, Svg, Text,
    TextArea,
};
use crate::view::compositor::{PaintGenerationTracker, PropertyTrees};
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::test_support::{commit_child, commit_element, measure_and_place, new_test_arena};
use crate::view::{ImageSource, SvgSource, image_resource};
use std::sync::Arc;

use super::{FrameDisposition, Viewport, finish_frame_dirty_lifecycle};

mod composite_dirty_tests;
mod frame_failure_tests;
#[cfg(not(target_arch = "wasm32"))]
mod layout_transition_tests;
#[cfg(not(target_arch = "wasm32"))]
mod native_component_inventory_tests;
#[cfg(not(target_arch = "wasm32"))]
mod native_host_effect_tests;
pub(super) mod planned_frame;
mod property_nesting_tests;

fn constraints() -> (LayoutConstraints, LayoutPlacement) {
    (
        LayoutConstraints {
            max_width: 320.0,
            max_height: 240.0,
            viewport_width: 320.0,
            viewport_height: 240.0,
            percent_base_width: Some(320.0),
            percent_base_height: Some(240.0),
        },
        LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: 320.0,
            available_height: 240.0,
            viewport_width: 320.0,
            viewport_height: 240.0,
            percent_base_width: Some(320.0),
            percent_base_height: Some(240.0),
        },
    )
}

fn colored_element(id: u64, x: f32, color: Color) -> Element {
    let mut element = Element::new_with_id(id, x, 20.0, 80.0, 40.0);
    let mut style = Style::new();
    style.insert(PropertyId::BackgroundColor, ParsedValue::color_like(color));
    element.apply_style(style);
    element
}

fn prepared_safe_leaf() -> (NodeArena, Vec<NodeKey>) {
    let mut arena = new_test_arena();
    let root = commit_element(
        &mut arena,
        Box::new(colored_element(1, 10.0, Color::rgb(230, 20, 30))),
    );
    let (measure, place) = constraints();
    measure_and_place(&mut arena, root, measure, place);
    (arena, vec![root])
}

fn synced_paint_state(
    arena: &NodeArena,
    roots: &[NodeKey],
) -> (PropertyTrees, PaintGenerationTracker) {
    let mut properties = PropertyTrees::default();
    properties.sync(arena, roots);
    let mut generations = PaintGenerationTracker::default();
    generations.sync(arena, roots, &properties);
    (properties, generations)
}

/// A metadata pass and a full recording agree on what there is.
fn assert_manifests_match(
    label: &str,
    arena: &NodeArena,
    roots: &[NodeKey],
    properties: &PropertyTrees,
    generations: &PaintGenerationTracker,
) {
    use crate::view::paint::CoverageRecordingMode::{FullArtifact, MetadataOnly};
    let [metadata, full] = [MetadataOnly, FullArtifact].map(|mode| {
        crate::view::paint::record_coverage_manifest(
            arena,
            roots,
            true,
            mode,
            properties,
            generations,
        )
    });
    assert!(
        crate::view::paint::canonical_manifest_matches_for_test(&metadata, &full),
        "{label}"
    );
}

fn observe_compositor_state(
    arena: &NodeArena,
    roots: &[NodeKey],
    properties: &mut PropertyTrees,
    generations: &mut PaintGenerationTracker,
) {
    properties.sync(arena, roots);
    generations.sync(arena, roots, properties);
}

fn set_opacity_with_invalidation(arena: &mut NodeArena, key: NodeKey, opacity: f32) {
    arena
        .mutate_element_with_invalidation(key, |element, cx| {
            element
                .as_any_mut()
                .downcast_mut::<Element>()
                .expect("test root should be Element")
                .set_opacity_with_invalidation(opacity, cx);
        })
        .expect("test root should exist");
}

fn assert_consumed_dirty_cleared(arena: &NodeArena, key: NodeKey) {
    let consumed = DirtyFlags::PAINT.union(DirtyFlags::COMPOSITE);
    assert!(
        !arena
            .get(key)
            .expect("test node should exist")
            .element
            .local_dirty_flags()
            .intersects(consumed)
    );
    assert!(!arena.arena_local_dirty(key).intersects(consumed));
    assert!(!arena.cached_subtree_dirty(key).intersects(consumed));
}

fn assert_composite_dirty_preserved(arena: &NodeArena, key: NodeKey) {
    assert!(
        arena
            .get(key)
            .expect("test node should exist")
            .element
            .local_dirty_flags()
            .contains(DirtyFlags::COMPOSITE)
    );
    assert!(arena.arena_local_dirty(key).contains(DirtyFlags::COMPOSITE));
    assert!(
        arena
            .cached_subtree_dirty(key)
            .contains(DirtyFlags::COMPOSITE)
    );
}
