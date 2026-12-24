use super::*;
use crate::style::{Opacity, Transform, Translate};
use crate::view::test_support::{commit_child, commit_element, get_element_mut};

mod single_viewport_tests;
pub(super) use single_viewport_tests::read_submitted_texture;

#[derive(Clone, Copy, Debug)]
enum StyleScene {
    ScrollingGradient,
    TranslucentFill,
}

impl StyleScene {
    fn states(self) -> [([f32; 2], f32); 3] {
        match self {
            Self::ScrollingGradient => [([3.0, 0.0], 8.0), ([3.0, 0.0], 16.0), ([9.0, 4.0], 16.0)],
            Self::TranslucentFill => [([9.0, 4.0], 0.0), ([17.0, 4.0], 0.0), ([9.0, 4.0], 0.0)],
        }
    }
}

struct StyleFixture {
    scene: StyleScene,
    layout_viewport: Viewport,
    arena: NodeArena,
    root: crate::view::node_arena::NodeKey,
    transformed: crate::view::node_arena::NodeKey,
    content_style: Style,
    properties: PropertyTrees,
    generations: PaintGenerationTracker,
}

fn sized_grid(width: f32, height: f32) -> Style {
    let mut style = Style::new();
    style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    style.insert(PropertyId::Width, ParsedValue::Length(Length::px(width)));
    style.insert(PropertyId::Height, ParsedValue::Length(Length::px(height)));
    style
}

impl StyleFixture {
    fn new(scene: StyleScene) -> Self {
        let mut arena = NodeArena::new();
        let (root, transformed, content_style) = match scene {
            StyleScene::ScrollingGradient => {
                let mut root = Element::new_with_id(0xb4_8101, 0.0, 0.0, 48.0, 40.0);
                let mut style = sized_grid(48.0, 40.0);
                style.insert(
                    PropertyId::ScrollDirection,
                    ParsedValue::ScrollDirection(ScrollDirection::Vertical),
                );
                root.apply_style(style);
                let root = commit_element(&mut arena, Box::new(root));
                let mut content = Element::new_with_id(0xb4_8102, 0.0, 0.0, 48.0, 120.0);
                let mut style = sized_grid(48.0, 120.0);
                // Keep this a gradient-only background, even if style defaults
                // change: it must paint without a solid fill.
                style.insert(
                    PropertyId::BackgroundColor,
                    ParsedValue::color_like(Color::rgba(0, 0, 0, 0)),
                );
                let gradient = Gradient::linear(SideOrCorner::Bottom)
                    .stop(Color::rgb(224, 36, 28), Some(Length::percent(0.0)))
                    .stop(Color::rgb(224, 36, 28), Some(Length::percent(20.0)))
                    .stop(Color::rgb(24, 72, 224), Some(Length::percent(20.0)))
                    .stop(Color::rgb(24, 72, 224), Some(Length::percent(100.0)))
                    .build();
                style.set_background_image(gradient);
                content.apply_style(style.clone());
                let transformed = commit_child(&mut arena, root, Box::new(content));
                (root, transformed, style)
            }
            StyleScene::TranslucentFill => {
                let mut root = Element::new_with_id(0xb4_8201, 0.0, 0.0, 20.0, 16.0);
                let mut style = sized_grid(20.0, 16.0);
                style.insert(
                    PropertyId::BackgroundColor,
                    ParsedValue::color_like(Color::rgb(224, 36, 28)),
                );
                style.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
                root.apply_style(style.clone());
                let root = commit_element(&mut arena, Box::new(root));
                (root, root, style)
            }
        };
        Self {
            scene,
            layout_viewport: Viewport::new(),
            arena,
            root,
            transformed,
            content_style,
            properties: PropertyTrees::default(),
            generations: PaintGenerationTracker::default(),
        }
    }

    fn update(&mut self, translation: [f32; 2], scroll_y: f32) {
        self.content_style.set_transform(translate(translation));
        get_element_mut::<Element>(&self.arena, self.transformed)
            .apply_style(self.content_style.clone());
        // restore_scroll_offset only installs the offset and marks placement dirty;
        // it does not need a preceding layout. Apply all inputs, then perform
        // exactly one production layout pass per state for both scenes.
        if matches!(self.scene, StyleScene::ScrollingGradient) {
            get_element_mut::<Element>(&self.arena, self.root)
                .restore_scroll_offset((0.0, scroll_y));
        }
        // Establish actual spatial snapshots without a resolved-transform hook.
        self.layout();
        self.observe();
        let node = self.arena.get(self.transformed).unwrap();
        assert!(
            node.element
                .compositor_spatial_placement_snapshot()
                .is_some()
        );
        let snapshot = self
            .properties
            .transforms
            .values()
            .find(|node| node.owner == self.transformed)
            .unwrap();
        assert_eq!(
            snapshot.local_matrix.to_cols_array(),
            glam::Mat4::from_translation(glam::Vec3::new(translation[0], translation[1], 0.0))
                .to_cols_array()
        );
    }

    fn observe(&mut self) {
        // Observe only after layout. Refresh caches from local dirty truth;
        // neither generations nor dirty flags are forced clean by this fixture.
        self.arena.refresh_subtree_dirty_cache(self.root);
        self.properties.sync(&self.arena, &[self.root]);
        assert!(
            self.properties.validation_errors.is_empty(),
            "{:?}",
            self.properties.validation_errors
        );
        self.generations
            .sync(&self.arena, &[self.root], &self.properties);
    }

    fn layout(&mut self) {
        crate::view::viewport::layout_artifact_style_scene_for_test(
            &mut self.layout_viewport,
            &mut self.arena,
            self.root,
            [WIDTH as f32, HEIGHT as f32],
        );
    }

    fn artifact(&self) -> crate::view::paint::RecordedFrame {
        record_surface_dag_frame_artifact(
            &self.arena,
            &[self.root],
            &self.properties,
            &self.generations,
        )
    }
}

/// Scrolled content with a transform is drawn where the scroll and the
/// transform put it, inside the scrollport only.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_scrolled_and_translated_gradient_pixels() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native hardware graphics context");
    let scene = StyleScene::ScrollingGradient;
    for dpr in [1_u32, 2] {
        let StyleFixture {
            arena,
            root,
            transformed,
            mut content_style,
            ..
        } = StyleFixture::new(scene);
        let mut viewport = Viewport::new();
        viewport.install_single_viewport_scene_for_test(arena, root);
        for (frame, (translation, scroll_y)) in scene.states().into_iter().enumerate() {
            content_style.set_transform(translate(translation));
            let arena = viewport.node_arena();
            get_element_mut::<Element>(arena, transformed).apply_style(content_style.clone());
            get_element_mut::<Element>(arena, root).restore_scroll_offset((0.0, scroll_y));
            viewport.begin_offscreen_test_frame(
                gpu.device.clone(),
                gpu.queue.clone(),
                WIDTH * dpr,
                HEIGHT * dpr,
                FORMAT,
            )?;
            viewport.set_scale_factor(dpr as f32);
            let observed = viewport.render_single_viewport_scene_for_test()?;
            let pixels =
                read_submitted_texture(&observed.texture, gpu, [WIDTH * dpr, HEIGHT * dpr])?;
            validate_style_pixels(&pixels, scene, translation, scroll_y, dpr, frame)?;
            // Neither moving nor scrolling the content draws it again.
            let action = match frame {
                0 => DebugSurfaceAction::Reraster,
                _ => DebugSurfaceAction::Reuse,
            };
            assert_eq!(observed.actions, [action], "DPR {dpr} frame {frame}");
            let bytes = 48 * 120 * 4 * u64::from(dpr * dpr);
            assert_eq!(observed.texture_bytes, bytes);
        }
    }
    Ok(())
}

fn translate([x, y]: [f32; 2]) -> Transform {
    Transform::new([Translate::xy(Length::px(x), Length::px(y))])
}

// Absolute expectations are derived from fixture geometry, not a readback.
fn style_pixel_probes(
    scene: StyleScene,
    translation: [f32; 2],
    scroll_y: f32,
) -> Vec<(u32, u32, [u8; 4])> {
    let probes = match scene {
        StyleScene::ScrollingGradient => {
            let boundary_y = 24.0 + translation[1] - scroll_y;
            vec![
                (translation[0] + 4.0, boundary_y - 4.0, [190_u8, 4, 3, 255]),
                (translation[0] + 4.0, boundary_y + 4.0, [2, 17, 190, 255]),
                (1.0, 12.0, [0, 0, 0, 0]),
                (49.0, 12.0, [0, 0, 0, 0]),
                // Stay inside the translated content horizontally so that
                // transparency here can only be established by bottom clipping.
                (translation[0] + 4.0, 41.0, [0, 0, 0, 0]),
            ]
        }
        StyleScene::TranslucentFill => vec![
            (translation[0] + 3.0, 7.0, [190, 4, 3, 128]),
            (translation[0] - 2.0, 7.0, [0, 0, 0, 0]),
            (translation[0] + 22.0, 7.0, [0, 0, 0, 0]),
        ],
    };
    let probes = probes.into_iter();
    let probes = probes.inspect(|(x, y, _)| {
        assert!((0.0..WIDTH as f32).contains(x) && (0.0..HEIGHT as f32).contains(y));
    });
    probes
        .map(|(x, y, expected)| (x as u32, y as u32, expected))
        .collect()
}

fn validate_style_pixels(
    pixels: &[u8],
    scene: StyleScene,
    translation: [f32; 2],
    scroll_y: f32,
    dpr: u32,
    frame: usize,
) -> Result<(), String> {
    let probes = style_pixel_probes(scene, translation, scroll_y);
    for (x, y, expected) in probes {
        let i = ((y * dpr * WIDTH * dpr + x * dpr) * 4) as usize;
        let actual: [u8; 4] = pixels[i..i + 4].try_into().unwrap();
        if actual
            .into_iter()
            .zip(expected)
            .any(|(a, e)| a.abs_diff(e) > 1)
        {
            let mut extent = [u32::MAX, u32::MAX, 0, 0];
            for py in 0..HEIGHT * dpr {
                for px in 0..WIDTH * dpr {
                    if pixels[((py * WIDTH * dpr + px) * 4 + 3) as usize] != 0 {
                        extent[0] = extent[0].min(px);
                        extent[1] = extent[1].min(py);
                        extent[2] = extent[2].max(px);
                        extent[3] = extent[3].max(py);
                    }
                }
            }
            return Err(format!(
                "{scene:?} DPR {dpr} frame {frame} @({x},{y}): {actual:?}, expected {expected:?}, visible extent={extent:?}"
            ));
        }
    }
    Ok(())
}

#[test]
fn a_gradient_without_a_fill_records_after_layout() {
    let mut fixture = StyleFixture::new(StyleScene::ScrollingGradient);
    fixture.update([3.0, 0.0], 8.0);
    let artifact = fixture.artifact();
    let gradients: Vec<_> = artifact
        .ops
        .iter()
        .filter_map(|op| match op {
            crate::view::paint::PaintOp::DrawRect(op) if op.params.gradient.is_some() => Some(op),
            _ => None,
        })
        .collect();
    assert_eq!(
        gradients.len(),
        1,
        "layout must not cull a gradient-only background"
    );
    assert_eq!(gradients[0].params.size, [48.0, 120.0]);
    assert_eq!(
        gradients[0].params.fill_color[3], 0.0,
        "a solid background must not mask the gradient-only culling regression"
    );
}

#[test]
fn unchanged_layout_preserves_dirty_and_generations() {
    // These fixtures have no asynchronous resource hosts. This verifies their
    // repeated-layout behavior, not universal run_layout_pass idempotence.
    for scene in [StyleScene::ScrollingGradient, StyleScene::TranslucentFill] {
        let mut fixture = StyleFixture::new(scene);
        for (translation, scroll_y) in scene.states() {
            fixture.update(translation, scroll_y);
            let owners = [fixture.root, fixture.transformed];
            let snapshot = |fixture: &StyleFixture| {
                owners.map(|owner| {
                    (
                        fixture.generations.snapshot(owner).unwrap(),
                        fixture
                            .arena
                            .get(owner)
                            .unwrap()
                            .element
                            .local_dirty_flags(),
                        fixture.arena.arena_local_dirty(owner),
                        fixture.arena.cached_subtree_dirty(owner),
                    )
                })
            };
            let before = snapshot(&fixture);
            fixture.layout();
            fixture.observe();
            assert_eq!(
                snapshot(&fixture),
                before,
                "unchanged layout drifted for {scene:?} at {translation:?}/{scroll_y}"
            );
        }
    }
}
