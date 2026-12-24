use super::scene_renderer::{BUDGET, SceneRenderer, draw_and_reuse, small_view};
use super::*;

/// Snaps to [4, -2] at one pixel per point.
const HOST_OFFSET: [f32; 2] = [3.5, -2.25];

type Fixture = (NodeArena, NodeKey, PropertyTrees, PaintGenerationTracker);

fn record((arena, root, properties, generations): Fixture) -> RecordedFrame {
    record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations)
}

pub(super) struct NativeArtifactTextThreadCacheCleanup;

impl Drop for NativeArtifactTextThreadCacheCleanup {
    fn drop(&mut self) {
        crate::view::render_pass::text_pass::clear_text_resources_cache();
    }
}

fn set_position(element: &mut Element, x: f32, y: f32) {
    element.layout_state.layout_position.x = x;
    element.layout_state.layout_position.y = y;
    element.layout_state.layout_inner_position.x = x;
    element.layout_state.layout_inner_position.y = y;
    element.layout_state.layout_flow_position.x = x;
    element.layout_state.layout_flow_position.y = y;
    element.layout_state.layout_flow_inner_position.x = x;
    element.layout_state.layout_flow_inner_position.y = y;
    element.clear_local_dirty_flags(DirtyPassMask::LAYOUT.union(DirtyPassMask::PLACEMENT));
}

fn nested_scroll_leaf_fixture(
    outer_offset_y: f32,
    inner_offset_y: f32,
) -> (NodeArena, NodeKey, PropertyTrees, PaintGenerationTracker) {
    let (arena, outer, inner, leaf, mut properties, mut generations) = nested_scroll_plan_fixture();
    let host_origin = [10.0, 20.0];
    {
        let mut element = crate::view::test_support::get_element_mut::<Element>(&arena, outer);
        set_position(&mut element, host_origin[0], host_origin[1]);
        element.restore_scroll_offset((0.0, outer_offset_y));
        element.clear_local_dirty_flags(DirtyPassMask::LAYOUT.union(DirtyPassMask::PLACEMENT));
    }
    {
        let mut element = crate::view::test_support::get_element_mut::<Element>(&arena, inner);
        set_position(
            &mut element,
            host_origin[0],
            host_origin[1] - outer_offset_y,
        );
        element.restore_scroll_offset((0.0, inner_offset_y));
        element.clear_local_dirty_flags(DirtyPassMask::LAYOUT.union(DirtyPassMask::PLACEMENT));
    }
    {
        let target = [
            host_origin[0],
            host_origin[1] - outer_offset_y - inner_offset_y,
        ];
        let mut node = arena.get_mut(leaf).expect("nested leaf exists");
        let bounds = node.element.box_model_snapshot();
        node.element
            .translate_in_place(target[0] - bounds.x, target[1] - bounds.y);
        node.element
            .clear_local_dirty_flags(DirtyPassMask::LAYOUT.union(DirtyPassMask::PLACEMENT));
    }
    arena.refresh_subtree_dirty_cache(outer);
    properties.sync(&arena, &[outer]);
    generations.sync(&arena, &[outer], &properties);
    assert_eq!(properties.scrolls.len(), 2);
    (arena, outer, properties, generations)
}

fn nested_multi_leaf_fixture() -> (NodeArena, NodeKey, PropertyTrees, PaintGenerationTracker) {
    let (mut arena, outer, mut properties, mut generations) = nested_scroll_leaf_fixture(13.0, 9.0);
    let inner = arena.children_of(outer)[0];
    assert_eq!(arena.children_of(inner).len(), 1);

    let mut extra = Element::new_with_id(0xc3_c320, 62.0, 12.0, 28.0, 24.0);
    extra.set_background_color_value(Color::rgb(32, 208, 104));
    set_position(&mut extra, 62.0, 12.0);
    let extra = arena.insert(Node::new(Box::new(extra)));
    arena.set_parent(extra, Some(inner));
    arena.push_child(inner, extra);
    arena
        .get_mut(extra)
        .expect("extra nested leaf")
        .element
        .clear_local_dirty_flags(DirtyFlags::ALL);
    arena.clear_arena_dirty_subtree(extra, DirtyFlags::ALL);
    arena.refresh_subtree_dirty_cache(outer);
    properties.sync(&arena, &[outer]);
    generations.sync(&arena, &[outer], &properties);
    assert_eq!(arena.children_of(inner).len(), 2, "two ordinary leaves");
    (arena, outer, properties, generations)
}

fn layout_leaf(arena: &mut NodeArena, leaf: NodeKey) {
    arena.with_element_taken(leaf, |element, arena| {
        element.sync_arena(arena);
        element.measure(
            LayoutConstraints {
                max_width: 100.0,
                max_height: 600.0,
                viewport_width: 640.0,
                viewport_height: 480.0,
                percent_base_width: Some(100.0),
                percent_base_height: Some(600.0),
            },
            arena,
        );
        element.place(
            LayoutPlacement {
                parent_x: 10.0,
                parent_y: 20.0,
                visual_offset_x: 0.0,
                visual_offset_y: 0.0,
                available_width: 100.0,
                available_height: 600.0,
                viewport_width: 640.0,
                viewport_height: 480.0,
                percent_base_width: Some(100.0),
                percent_base_height: Some(600.0),
            },
            arena,
        );
        element.clear_local_dirty_flags(crate::view::base_component::DirtyFlags::ALL);
    });
    arena.clear_arena_dirty_subtree(leaf, crate::view::base_component::DirtyFlags::ALL);
}

/// Text whose geometry belongs to an inline formatting context.
fn nested_text_fixture() -> (NodeArena, NodeKey, PropertyTrees, PaintGenerationTracker) {
    let (mut arena, outer, _, leaf, _, _) = nested_scroll_plan_fixture();
    let mut text = Text::new_with_id(
        0x1251_03,
        0.0,
        0.0,
        100.0,
        600.0,
        "standalone nested retained text at a fractional origin",
    );
    text.set_font("sans-serif");
    text.set_font_size(18.5);
    text.set_color(Color::rgb(31, 91, 173));
    text.set_opacity(1.0);
    {
        let mut node = arena.get_mut(leaf).unwrap();
        *node.element = Box::new(text);
    }
    arena.refresh_stable_id_index();
    layout_leaf(&mut arena, leaf);
    let (paint_input, carets, bounds) = {
        let node = arena.get(leaf).unwrap();
        let text = node.element.as_any().downcast_ref::<Text>().unwrap();
        let bounds = node.element.box_model_snapshot();
        (
            text.shaped_context_for_test()
                .unwrap()
                .text_pass_paint_input(),
            text.carets_for_test(),
            bounds,
        )
    };
    arena
        .get_mut(leaf)
        .unwrap()
        .element
        .as_any_mut()
        .downcast_mut::<Text>()
        .unwrap()
        .install_inline_ifc_owned_geometry(
            Vec::new(),
            carets,
            std::sync::Arc::new(paint_input),
            crate::ui::Rect {
                x: bounds.x,
                y: bounds.y,
                width: bounds.width,
                height: bounds.height,
            },
            crate::view::node_arena::NodeChange::Mutation,
        );
    arena.refresh_subtree_dirty_cache(outer);
    let (properties, generations) = sync_identity(&arena, &[outer]);
    (arena, outer, properties, generations)
}

/// Red content that turns blue 33 pixels down, in a box at [8, 8, 48, 40].
fn single_scroll_fixture(
    offset_y: f32,
) -> (NodeArena, NodeKey, PropertyTrees, PaintGenerationTracker) {
    const ROOT_X: f32 = 8.0;
    const ROOT_Y: f32 = 8.0;
    const SCROLLPORT_WIDTH: f32 = 48.0;
    const SCROLLPORT_HEIGHT: f32 = 40.0;
    const CONTENT_HEIGHT: f32 = 300.0;

    let mut root = Element::new_with_id(
        0x5c_1101,
        ROOT_X,
        ROOT_Y,
        SCROLLPORT_WIDTH,
        SCROLLPORT_HEIGHT,
    );
    let mut root_style = Style::new();
    root_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    root_style.insert(
        PropertyId::ScrollDirection,
        ParsedValue::ScrollDirection(crate::style::ScrollDirection::Vertical),
    );
    root_style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(12, 18, 28)),
    );
    root.apply_style(root_style);

    let mut child = Element::new_with_id(
        0x5c_1102,
        ROOT_X,
        ROOT_Y - offset_y,
        SCROLLPORT_WIDTH,
        CONTENT_HEIGHT,
    );
    let transition_percent = 33.0 / CONTENT_HEIGHT * 100.0;
    let sharp_gradient = Gradient::linear(SideOrCorner::Bottom)
        .stop(Color::rgb(224, 36, 28), Some(Length::percent(0.0)))
        .stop(
            Color::rgb(224, 36, 28),
            Some(Length::percent(transition_percent)),
        )
        .stop(
            Color::rgb(24, 72, 224),
            Some(Length::percent(transition_percent)),
        )
        .stop(Color::rgb(24, 72, 224), Some(Length::percent(100.0)))
        .build();
    let mut child_style = Style::new();
    child_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    child_style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(224, 36, 28)),
    );
    child_style.set_background_image(sharp_gradient);
    child.apply_style(child_style);

    let mut arena = NodeArena::new();
    let root = arena.insert(Node::new(Box::new(root)));
    let child = arena.insert(Node::new(Box::new(child)));
    arena.set_parent(child, Some(root));
    arena.push_child(root, child);
    {
        let mut root_node = arena.get_mut(root).unwrap();
        let root_element = root_node
            .element
            .as_any_mut()
            .downcast_mut::<Element>()
            .unwrap();
        root_element.layout_state.content_size = Size {
            width: SCROLLPORT_WIDTH,
            height: CONTENT_HEIGHT,
        };
        root_element.restore_scroll_offset((0.0, offset_y));
        root_element.clear_local_dirty_flags(DirtyPassMask::LAYOUT.union(DirtyPassMask::PLACEMENT));
    }
    arena
        .get_mut(child)
        .unwrap()
        .element
        .clear_local_dirty_flags(DirtyPassMask::LAYOUT.union(DirtyPassMask::PLACEMENT));
    arena.refresh_subtree_dirty_cache(root);
    let mut properties = PropertyTrees::default();
    properties.sync(&arena, &[root]);
    assert!(
        properties.validation_errors.is_empty(),
        "GPU scroll-scene fixture property errors: {:?}",
        properties.validation_errors
    );
    let mut generations = PaintGenerationTracker::default();
    generations.sync(&arena, &[root], &properties);
    (arena, root, properties, generations)
}

#[test]
#[ignore = "requires native GPU adapter"]
fn native_nested_scroll_multi_leaf_matches_geometry() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native GPU initialized");
    let adapter = gpu.label();
    // The host placement [3.5, -2.25] snaps to [4, -2], so the outer
    // scrollport [14, 18] + [100, 80] meets the 67x64 target in
    // [14, 67) x [18, 64), painted in the hosts' background. The extra green
    // leaf moves to [66, 10] + [28, 24]: inside the target only its first
    // column shows, clipped to the scrollport's top, all of it in the edge's
    // coverage band. The pixel either side of every edge is skipped.
    let background = rgba8_unorm(Color::rgb(24, 48, 72));
    let expected = |pixels: &[u8], case: &str| {
        let near = |value: u32, edge: u32| value + 1 >= edge && value <= edge;
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                if near(x, 14) || near(y, 18) || near(x, 66) && y <= 34 || near(y, 34) && x >= 65 {
                    continue;
                }
                let want = if x < 14 || y < 18 {
                    [0, 0, 0, 0]
                } else {
                    background
                };
                let actual = pixel_at(pixels, x, y)?;
                if actual != want {
                    return Err(format!(
                        "{case}: ({x},{y}) is {actual:?}, expected {want:?} on {adapter}"
                    ));
                }
            }
        }
        let [r, g, b, _] = pixel_at(pixels, 66, 25)?;
        if g <= r.max(b) {
            return Err(format!(
                "{case}: the green leaf's visible column (66,25) is not green on {adapter}: {:?}",
                pixel_at(pixels, 66, 25)?
            ));
        }
        Ok(())
    };
    let artifact = record(nested_multi_leaf_fixture());
    let (_, pixels) = draw_and_reuse(gpu, &artifact, &small_view(HOST_OFFSET, None))?;
    expected(&pixels, "nested leaves")
}

#[test]
#[ignore = "requires native GPU adapter"]
fn native_nested_inline_text_paints_inside_its_scrollport() -> Result<(), String> {
    let _thread_cache_cleanup = NativeArtifactTextThreadCacheCleanup;
    crate::view::render_pass::text_pass::clear_text_resources_cache();
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native GPU initialized");
    let adapter = gpu.label();
    // Glyph coverage has no geometric oracle. The snapped outer scrollport
    // [14, 18] + [100, 80] must clip everything; inside it each pixel is the
    // hosts' background, or that background blended toward the glyph color by
    // one coverage value, which the green and blue channels must agree on.
    // The fixture builds its IFC-owned geometry from the standalone Text's
    // shaped context, which Text shapes with a constant black brush; Text
    // draws either geometry in its own color, here rgb(31, 91, 173).
    let background = rgba8_unorm(Color::rgb(24, 48, 72));
    let glyph = rgba8_unorm(Color::rgb(31, 91, 173));
    let expected = |pixels: &[u8], case: &str| {
        let near = |value: u32, edge: u32| value + 1 >= edge && value <= edge;
        let mut inked = 0;
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                if near(x, 14) || near(y, 18) {
                    continue;
                }
                let actual = pixel_at(pixels, x, y)?;
                if x < 14 || y < 18 {
                    if actual != [0, 0, 0, 0] {
                        return Err(format!(
                            "{case}: ({x},{y}) outside the scrollport is {actual:?} on {adapter}"
                        ));
                    }
                    continue;
                }
                if actual == background {
                    continue;
                }
                let coverage = |channel: usize| {
                    (f32::from(actual[channel]) - f32::from(background[channel]))
                        / (f32::from(glyph[channel]) - f32::from(background[channel]))
                };
                let (green, blue) = (coverage(1), coverage(2));
                let red_bounded = actual[0] + 1 >= background[0].min(glyph[0])
                    && actual[0] <= background[0].max(glyph[0]) + 1;
                if actual[3] != 255
                    || !red_bounded
                    || !(-0.15..=1.15).contains(&green)
                    || !(-0.15..=1.15).contains(&blue)
                    // One code of the background's green 8 is 0.125 coverage.
                    || (green - blue).abs() > 0.2
                {
                    return Err(format!(
                        "{case}: ({x},{y}) is {actual:?}, not a blend of {background:?} toward {glyph:?} on {adapter}"
                    ));
                }
                inked += 1;
            }
        }
        if inked < 32 {
            return Err(format!("{case}: only {inked} glyph pixels on {adapter}"));
        }
        Ok(())
    };
    let artifact = record(nested_text_fixture());
    let (_, pixels) = draw_and_reuse(gpu, &artifact, &small_view(HOST_OFFSET, None))?;
    expected(&pixels, "nested text")
}

/// One renderer draws both offsets, so the second frame starts from what the
/// first one kept.
#[test]
#[ignore = "requires native GPU adapter"]
fn native_scrolled_content_moves_inside_its_scrollport() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native GPU initialized");
    let adapter = gpu.label();
    let (red, blue) = ([224, 36, 28], [24, 72, 224]);
    let [red, blue] = [red, blue].map(|[r, g, b]| rgba8_unorm(Color::rgb(r, g, b)));
    let mut renderer = SceneRenderer::new([0.0; 4]);
    for (offset, turns_blue_at) in [(0.0, 41), (13.0, 28)] {
        let artifact = record(single_scroll_fixture(offset));
        let view = small_view([0.0; 2], None);
        let (pixels, _) = renderer.draw(gpu, &artifact, &view, BUDGET)?;
        let content = |_, y: u32| {
            let color = if y < turns_blue_at { red } else { blue };
            (y.abs_diff(turns_blue_at) > 1).then_some(color)
        };
        let case = format!("scrolled by {offset}");
        assert_rect_geometry(&pixels, [8, 8, 48, 40], content, &adapter, &case)?;
    }
    Ok(())
}
