use super::*;
use crate::style::Opacity;

mod alignment_tests;
mod ime_lifecycle_tests;
mod viewport_tests;

const EXTENT: [u32; 2] = [320, 240];

struct TextGpuCleanup;
impl Drop for TextGpuCleanup {
    fn drop(&mut self) {
        crate::view::render_pass::text_pass::clear_text_resources_cache();
    }
}

// Expected caret coordinates come from layout's navigation geometry, not a
// recorded op or a readback. Glyph shapes remain font-dependent.
fn fixture(case: u8) -> (NodeArena, Vec<NodeKey>, [f32; 2]) {
    let (mut arena, _, text) = if case == 3 {
        let (arena, roots, root, _, _) =
            prepared_projection_text_area_preedit_tree(8, "中🙂", Some((0, 7)));
        (arena, roots, root)
    } else if case == 2 {
        prepared_plain_text_area_preedit_tree("complete commands", 108.0, 3, "中🙂", Some((0, 7)))
    } else if case == 1 {
        prepared_plain_text_area_selection_tree("      ", 108.0, 0, 3)
    } else {
        prepared_plain_text_area_tree("")
    };
    let mut wrapper = Element::new_with_id(0xc1_3000, 0.0, 0.0, 320.0, 240.0);
    let mut style = Style::new();
    style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    style.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
    style.set_padding(
        crate::style::Padding::new()
            .left(Length::px(8.0))
            .top(Length::px(12.0)),
    );
    wrapper.apply_style(style);
    let root = crate::view::test_support::commit_element(&mut arena, Box::new(wrapper));
    let constraints = LayoutConstraints {
        max_width: 320.0,
        max_height: 240.0,
        viewport_width: 320.0,
        viewport_height: 240.0,
        percent_base_width: Some(320.0),
        percent_base_height: Some(240.0),
    };
    let placement = LayoutPlacement {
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
    };
    crate::view::test_support::measure_and_place(&mut arena, root, constraints, placement);
    arena.set_parent(text, Some(root));
    arena.set_children(root, vec![text]);
    arena.with_element_taken(text, |element, arena| {
        let text = element.as_any_mut().downcast_mut::<TextArea>().unwrap();
        text.color = Color::rgb(255, 0, 0);
        text.selection_background_color = Color::rgb(255, 0, 0);
        text.is_focused = true;
        text.caret_visible = case != 1;
        text.children_dirty = true;
        text.bump_unified_ifc_source_revision();
        text.measure(
            LayoutConstraints {
                max_width: 132.0,
                ..constraints
            },
            arena,
        );
        text.set_layout_offset(8.0, 12.0);
        text.place(placement, arena);
        text.caret_blink_epoch = None;
    });
    let node = arena.get(text).unwrap();
    let text_area = node.element.as_any().downcast_ref::<TextArea>().unwrap();
    let (x, y, height) = text_area.caret_screen_position(&arena).unwrap();
    assert!(height > 4.0);
    let caret = if case == 1 {
        [9.0, 14.0]
    } else if case == 3 {
        // Above the letter after it, which may be drawn over the caret.
        [x, y + height * 0.5 - 6.0]
    } else {
        [x, y + height * 0.5]
    };
    drop(node);
    let mut stack = vec![root];
    while let Some(key) = stack.pop() {
        stack.extend(arena.children_of(key));
        arena
            .get_mut(key)
            .unwrap()
            .element
            .clear_local_dirty_flags(DirtyFlags::ALL);
    }
    arena.clear_arena_dirty_subtree(root, DirtyFlags::ALL);
    arena.refresh_subtree_dirty_cache(root);
    (arena, vec![root], caret)
}

fn check_pixels(pixels: &[u8], caret: [f32; 2], dpr: u32, case: u8) {
    let width = EXTENT[0] * dpr;
    if case == 1 {
        let at = (((caret[1] as u32 * dpr) * width + caret[0] as u32 * dpr) * 4) as usize;
        for (actual, expected) in pixels[at..at + 4].iter().zip([255_u8, 0, 0, 128]) {
            assert!(
                actual.abs_diff(expected) <= 1,
                "case {case}, DPR {dpr}: {:?}",
                &pixels[at..at + 4]
            );
        }
        assert_eq!(&pixels[..4], &[0, 0, 0, 0]);
        return;
    }
    // Pick a physical pixel center inside the 1 logical-pixel-wide caret.
    let x = (caret[0] * dpr as f32 + 0.5).floor() as u32;
    let y = (caret[1] * dpr as f32).floor() as u32;
    assert!((x as f32 + 0.5) / dpr as f32 >= caret[0]);
    assert!((x as f32 + 0.5) / (dpr as f32) < caret[0] + 1.0);
    // The rectangle raster contract uses a one-physical-pixel smoothstep
    // around its signed edge distance. A 1px-wide caret has no fully covered
    // DPR1 sample: at its center coverage is 0.84375, not 1.0. Derive the
    // expected alpha from layout geometry and RGBA8/group quantization.
    let center = (x as f32 + 0.5) / dpr as f32;
    let distance = (center - (caret[0] + 0.5)).abs() - 0.5;
    let aa = 1.0 / dpr as f32;
    let t = ((aa - distance) / (2.0 * aa)).clamp(0.0, 1.0);
    let coverage = t * t * (3.0 - 2.0 * t);
    let expected_alpha = ((coverage * 255.0).round() * 0.5).round() as u8;
    let at = ((y * width + x) * 4) as usize;
    for (actual, expected) in pixels[at..at + 4]
        .iter()
        .zip([255_u8, 0, 0, expected_alpha])
    {
        assert!(
            actual.abs_diff(expected) <= 1,
            "caret case {case}, DPR {dpr}, ({x},{y}), expected alpha {expected_alpha}: {:?}",
            &pixels[at..at + 4]
        );
    }
    assert_eq!(
        &pixels[..4],
        &[0, 0, 0, 0],
        "outside content must be transparent"
    );
}
