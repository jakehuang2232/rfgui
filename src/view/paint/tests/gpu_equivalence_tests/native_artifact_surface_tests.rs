use super::scene_renderer::{BUDGET, SceneRenderer, draw_and_reuse, small_view};
use super::*;

/// Snaps to [4, -2] at one pixel per point.
const HOST_OFFSET: [f32; 2] = [3.5, -2.25];

fn fixture(with_border: bool) -> (NodeArena, Vec<NodeKey>) {
    let mut element =
        Element::new_with_id(if with_border { 202 } else { 201 }, 8.0, 8.0, 32.0, 24.0);
    let mut style = Style::new();
    style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(40, 80, 160)),
    );
    if with_border {
        style.set_border(Border::uniform(Length::px(4.0), &Color::rgb(220, 60, 20)));
    }
    element.apply_style(style);

    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(element));
    let (measure, place) = constraints();
    measure_and_place(&mut arena, root, measure, place);
    (arena, vec![root])
}

fn self_clip_fixture() -> (NodeArena, Vec<NodeKey>) {
    let mut clipped = Element::new_with_id(301, 0.0, 0.0, 20.0, 16.0);
    let mut clipped_style = Style::new();
    clipped_style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(220, 40, 30)),
    );
    clipped_style.insert(
        PropertyId::Position,
        ParsedValue::position(
            Position::absolute()
                .left(Length::px(30.0))
                .top(Length::px(8.0))
                .clip(ClipMode::AnchorParent),
        ),
    );
    clipped.apply_style(clipped_style);

    let mut sibling = Element::new_with_id(302, 30.0, 36.0, 20.0, 16.0);
    sibling.set_background_color_value(Color::rgb(30, 60, 220));

    let mut arena = new_test_arena();
    let clipped = commit_element(&mut arena, Box::new(clipped));
    let sibling = commit_element(&mut arena, Box::new(sibling));
    let measure = LayoutConstraints {
        max_width: WIDTH as f32,
        max_height: HEIGHT as f32,
        viewport_width: WIDTH as f32,
        viewport_height: HEIGHT as f32,
        percent_base_width: Some(WIDTH as f32),
        percent_base_height: Some(HEIGHT as f32),
    };
    let place = LayoutPlacement {
        parent_x: 0.0,
        parent_y: 0.0,
        visual_offset_x: 0.0,
        visual_offset_y: 0.0,
        available_width: WIDTH as f32,
        available_height: HEIGHT as f32,
        viewport_width: WIDTH as f32,
        viewport_height: HEIGHT as f32,
        percent_base_width: Some(WIDTH as f32),
        percent_base_height: Some(HEIGHT as f32),
    };
    measure_and_place(&mut arena, clipped, measure, place);
    measure_and_place(&mut arena, sibling, measure, place);
    (arena, vec![clipped, sibling])
}

fn transformed_rect_fixture() -> (NodeArena, NodeKey) {
    let mut element = Element::new_with_id(0xc3_a001, 10.0, 8.0, 28.0, 20.0);
    let mut style = Style::new();
    style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(210, 55, 25)),
    );
    style.set_border(Border::uniform(Length::px(2.0), &Color::rgb(30, 190, 80)));
    style.set_transform(Transform::new([Translate::x(Length::px(6.0))]));
    element.apply_style(style);

    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(element));
    let measure = LayoutConstraints {
        max_width: WIDTH as f32,
        max_height: HEIGHT as f32,
        viewport_width: WIDTH as f32,
        viewport_height: HEIGHT as f32,
        percent_base_width: Some(WIDTH as f32),
        percent_base_height: Some(HEIGHT as f32),
    };
    let place = LayoutPlacement {
        parent_x: 0.0,
        parent_y: 0.0,
        visual_offset_x: 0.0,
        visual_offset_y: 0.0,
        available_width: WIDTH as f32,
        available_height: HEIGHT as f32,
        viewport_width: WIDTH as f32,
        viewport_height: HEIGHT as f32,
        percent_base_width: Some(WIDTH as f32),
        percent_base_height: Some(HEIGHT as f32),
    };
    measure_and_place(&mut arena, root, measure, place);
    (arena, root)
}

fn nested_effect_fixture() -> (NodeArena, NodeKey) {
    let mut root = Element::new_with_id(0xc3_c210, 5.0, 5.0, 54.0, 48.0);
    let mut root_style = Style::new();
    root_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    root_style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(24, 64, 116)),
    );
    root_style.set_padding(
        crate::style::Padding::new()
            .left(Length::px(12.0))
            .top(Length::px(10.0)),
    );
    root.apply_style(root_style);

    let mut child = Element::new_with_id(0xc3_c211, 0.0, 0.0, 32.0, 26.0);
    let mut child_style = Style::new();
    child_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    child_style.insert(
        PropertyId::Opacity,
        ParsedValue::Opacity(crate::style::Opacity::new(0.625)),
    );
    child_style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(224, 72, 36)),
    );
    child.apply_style(child_style);

    let mut overlap = Element::new_with_id(0xc3_c212, 0.0, 0.0, 20.0, 16.0);
    let mut overlap_style = Style::new();
    overlap_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    overlap_style.insert(
        PropertyId::Position,
        ParsedValue::position(
            Position::absolute()
                .left(Length::px(8.0))
                .top(Length::px(6.0)),
        ),
    );
    overlap_style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(36, 184, 92)),
    );
    overlap.apply_style(overlap_style);

    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(root));
    let effect = commit_child(&mut arena, root, Box::new(child));
    commit_child(&mut arena, effect, Box::new(overlap));
    let (measure, place) = constraints();
    measure_and_place(&mut arena, root, measure, place);
    (arena, root)
}

fn record((arena, roots): (NodeArena, Vec<NodeKey>)) -> RecordedFrame {
    let (properties, generations) = sync_identity(&arena, &roots);
    record_surface_dag_frame_artifact(&arena, &roots, &properties, &generations)
}

/// The `fixture` rect at [8, 8, 32, 24]: its fill and, when bordered, a
/// four-pixel border; the pixel either side of the border's inner edge is
/// skipped.
fn assert_fixture_geometry(
    pixels: &[u8],
    with_border: bool,
    adapter: &str,
    case: &str,
) -> Result<(), String> {
    let fill = rgba8_unorm(Color::rgb(40, 80, 160));
    let border = rgba8_unorm(Color::rgb(220, 60, 20));
    assert_rect_geometry(
        pixels,
        [8, 8, 32, 24],
        |x, y| {
            if !with_border {
                return Some(fill);
            }
            let inner = |value: u32, start: u32, end: u32| value >= start && value < end;
            if inner(x, 13, 35) && inner(y, 13, 27) {
                Some(fill)
            } else if !inner(x, 11, 37) || !inner(y, 11, 29) {
                Some(border)
            } else {
                None
            }
        },
        adapter,
        case,
    )
}

/// The AnchorParent rect replaces the ancestor scissor at [30, 8, 20, 16];
/// the sibling drawn after it must not inherit that scissor.
fn validate_self_clip_pixels(pixels: &[u8], adapter: &str) -> Result<(), String> {
    let expected_clipped = rgba8_unorm(Color::rgb(220, 40, 30));
    let escaped = pixel_at(pixels, 35, 12)?;
    if escaped != expected_clipped {
        return Err(format!(
            "self clip: AnchorParent replace anchor is wrong on {adapter}: actual={escaped:?}, expected={expected_clipped:?}"
        ));
    }
    let restored = pixel_at(pixels, 35, 40)?;
    if restored != [0, 0, 0, 0] {
        return Err(format!(
            "self clip: restored sibling anchor is wrong on {adapter}: actual={restored:?}, expected=[0, 0, 0, 0]"
        ));
    }
    for y in 9..23 {
        for x in 31..49 {
            let actual = pixel_at(pixels, x, y)?;
            if actual != expected_clipped {
                return Err(format!(
                    "self clip: interior ({x},{y}) is wrong on {adapter}: actual={actual:?}, expected={expected_clipped:?}"
                ));
            }
        }
    }
    Ok(())
}

/// sRGB bytes in linear premultiplied form, before any target quantizes them.
fn linear_opaque(rgb: [u8; 3]) -> [f32; 4] {
    let [r, g, b] = rgb.map(|byte| {
        let encoded = f32::from(byte) / 255.0;
        if encoded <= 0.04045 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        }
    });
    [r, g, b, 1.0]
}

#[test]
#[ignore = "requires native GPU adapter"]
fn native_offscreen_artifact_pixels_match_geometry() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native GPU initialized");
    let adapter = gpu.label();
    let draw = |artifact: &RecordedFrame, incoming| {
        let view = small_view([0.0; 2], incoming);
        let drawn = SceneRenderer::new([0.0; 4]).draw(gpu, artifact, &view, BUDGET);
        drawn.map(|(pixels, _)| pixels)
    };
    for with_border in [false, true] {
        let pixels = draw(&record(fixture(with_border)), None)?;
        let case = format!("fill with border {with_border}");
        assert_fixture_geometry(&pixels, with_border, &adapter, &case)?;
    }
    let clipped = record(self_clip_fixture());
    let pixels = draw(&clipped, Some([0, 0, 16, HEIGHT]))?;
    validate_self_clip_pixels(&pixels, &adapter)
}

#[test]
#[ignore = "requires native GPU adapter"]
fn native_transform_matches_geometry_and_is_reused() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native GPU initialized");
    let adapter = gpu.label();
    // The fixture box [10, 8, 28, 20] moves 6 pixels right by its transform
    // and by the host placement [3.5, -2.25], which snaps to [4, -2] at DPR 1.
    let fill = rgba8_unorm(Color::rgb(210, 55, 25));
    let geometry = |pixels: &[u8], case: &str| {
        assert_rect_geometry(
            pixels,
            [20, 6, 28, 20],
            |x, y| (x >= 23 && x < 45 && y >= 9 && y < 23).then_some(fill),
            &adapter,
            case,
        )?;
        // No pixel of the 2-pixel border is clear of both its edges, so only
        // check that it reads as the green border, not the red fill or empty.
        let [r, g, _, a] = pixel_at(pixels, 21, 15)?;
        if g < 100 || r > 40 || a < 128 {
            return Err(format!(
                "{case}: border band (21,15) is not the green border on {adapter}: {:?}",
                pixel_at(pixels, 21, 15)?
            ));
        }
        Ok(())
    };
    let (arena, root) = transformed_rect_fixture();
    let artifact = record((arena, vec![root]));
    let (targets, pixels) = draw_and_reuse(gpu, &artifact, &small_view(HOST_OFFSET, None))?;
    assert_eq!(targets, 1);
    geometry(&pixels, "transform")
}

#[test]
#[ignore = "requires native GPU adapter"]
fn native_effect_fades_its_group_once_and_is_reused() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native GPU initialized");
    // After owner snapping the root is [9, 3] + [54, 48], the 0.625 group is
    // [21, 13] + [32, 26], and its green child is [29, 19] + [20, 16]. The
    // group rasters into an RGBA8 layer, then composites over the quantized
    // root background; quantize at both writes as the targets do.
    let background = quantize_premultiplied_rgba8(linear_opaque([24, 64, 116]));
    let group = |content: [u8; 3]| {
        let layer = quantize_premultiplied_rgba8(linear_opaque(content));
        premultiplied_to_readback_rgba8(quantize_premultiplied_rgba8(source_over(
            scale_premultiplied(layer, 0.625),
            background,
        )))
    };
    let root = premultiplied_to_readback_rgba8(background);
    let red = group([224, 72, 36]);
    let green = group([36, 184, 92]);
    let geometry = |pixels: &[u8], case: &str| {
        for (at, expected, region) in [
            // Immediately outside the group: no halo past its authored box.
            ([20, 20], root, "outside group left"),
            ([30, 12], root, "outside group top"),
            ([53, 20], root, "outside group right"),
            ([30, 39], root, "outside group bottom"),
            ([23, 15], red, "group without overlap"),
            ([51, 37], red, "group without overlap, far corner"),
            ([39, 27], green, "overlap, composed once"),
        ] {
            assert_pixel_near(
                pixels,
                at[0],
                at[1],
                expected,
                1,
                &format!("{case}/{region}"),
            )?;
        }
        Ok(())
    };
    let (arena, root) = nested_effect_fixture();
    let artifact = record((arena, vec![root]));
    let (targets, pixels) = draw_and_reuse(gpu, &artifact, &small_view(HOST_OFFSET, None))?;
    assert_eq!(targets, 1);
    geometry(&pixels, "effect")
}
