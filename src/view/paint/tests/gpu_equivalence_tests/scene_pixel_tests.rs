//! Recordings drawn from their scene.

use super::rect_instancing_tests::TextGpuCleanup;
use super::scene_renderer::{BUDGET, SceneRenderer};
use super::*;
use crate::ui::RsxNode;
use crate::view::frame_graph::scene::targets::retain::TargetUse;
use crate::view::paint::tests::scene_tests::frames::PlannedScene;
use crate::view::paint::tests::scene_tests::targets_tests::random_tree;
use crate::view::paint::tests::scene_tests::{Random, view};
use crate::view::viewport::{record_rendered_frame_for_test, set_scroll_offset_by_id};

mod kept_tests;
mod trees;

const EXTENT: [u32; 2] = [420, 360];
const BACKGROUND: [f32; 4] = [0.2, 0.4, 0.6, 1.0];
/// What rounding a blend can change.
const BLENDED_ONCE: u8 = 1;
/// The page all the trees are on.
const PAPER: [u8; 3] = [240, 236, 228];
const RED: [u8; 3] = [200, 30, 30];
const BLUE: [u8; 3] = [30, 30, 200];

/// Two renderers: one goes on from what it drew before, the other starts over
/// for every frame.
pub(super) struct Renderers<'a> {
    gpu: &'a NativeGpu,
    keeping: SceneRenderer,
    fresh: SceneRenderer,
}

/// A frame at some scale.
struct Drawn {
    pixels: Vec<u8>,
    width: usize,
    scale: f32,
}

impl Drawn {
    /// The color at a point in logical pixels.
    fn at(&self, at: [f32; 2]) -> [f32; 3] {
        let [x, y] = at.map(|at| (at * self.scale) as usize);
        let start = (y * self.width + x) * 4;
        std::array::from_fn(|channel| f32::from(self.pixels[start + channel]))
    }

    fn assert_colors<const N: usize>(&self, label: &str, expected: [([f32; 2], [f32; 3]); N]) {
        for (at, expected) in expected {
            let drawn = self.at(at);
            let is_close = std::iter::zip(drawn, expected).all(|(a, b)| (a - b).abs() < 2.0);
            let scale = self.scale;
            assert!(
                is_close,
                "{label} at {scale}: {drawn:?} at {at:?} instead of {expected:?}"
            );
        }
    }
}

fn linear(color: [u8; 3]) -> [f32; 3] {
    color.map(|channel| f32::from(srgb_byte_to_linear_surface_byte(channel)))
}

/// `over` at half opacity.
fn mix(over: [u8; 3], under: [u8; 3]) -> [f32; 3] {
    let (over, under) = (linear(over), linear(under));
    std::array::from_fn(|channel| (over[channel] + under[channel]) / 2.0)
}

fn largest_difference(a: &[u8], b: &[u8]) -> u8 {
    let differences = std::iter::zip(a, b).map(|(a, b)| a.abs_diff(*b));
    differences.max().unwrap_or(0)
}

impl<'a> Renderers<'a> {
    pub(super) fn new(gpu: &'a NativeGpu) -> Self {
        Self {
            gpu,
            keeping: SceneRenderer::new(BACKGROUND),
            fresh: SceneRenderer::new(BACKGROUND),
        }
    }

    /// What both draw, the one that keeps its targets first.
    fn draw_both(&mut self, artifact: &PaintArtifact, view: &View) -> Result<[Vec<u8>; 2], String> {
        let (kept, _) = self.keeping.draw(self.gpu, artifact, view, BUDGET)?;
        self.fresh.scene = PlannedScene::default();
        let (fresh, _) = self.fresh.draw(self.gpu, artifact, view, 0)?;
        Ok([kept, fresh])
    }

    fn draw(
        &mut self,
        label: &str,
        artifact: &PaintArtifact,
        view: &View,
    ) -> Result<Vec<u8>, String> {
        let [kept, fresh] = self.draw_both(artifact, view)?;
        let by = largest_difference(&kept, &fresh);
        assert!(by <= BLENDED_ONCE, "{label} in {view:?}: {by}");
        Ok(kept)
    }

    /// The largest difference between the two, or `None` when nothing is
    /// drawn.
    pub(super) fn difference(
        &mut self,
        label: &str,
        artifact: &PaintArtifact,
        view: &View,
    ) -> Option<u8> {
        let drawn = self.draw_both(artifact, view);
        let [kept, fresh] = drawn.unwrap_or_else(|error| panic!("{label}: {error}"));
        let is_plain = |pixels: &[u8]| pixels.chunks_exact(4).all(|pixel| pixel == &pixels[..4]);
        (!is_plain(&kept)).then(|| largest_difference(&kept, &fresh))
    }

    fn draw_tree(&mut self, label: &str, tree: &RsxNode, scale: f32) -> Result<Drawn, String> {
        let artifact = self.record(tree, &[], scale, |_| true)?;
        let view = view(scale, [0.0; 2], None);
        Ok(Drawn {
            pixels: self.draw(label, &artifact, &view)?,
            width: view.target_size[0] as usize,
            scale,
        })
    }

    /// What `tree` records, its scroll containers from the outside in at
    /// `offsets`.
    fn record(
        &self,
        tree: &RsxNode,
        offsets: &[f32],
        scale: f32,
        is_ready: impl Fn(&PaintArtifact) -> bool,
    ) -> Result<PaintArtifact, String> {
        let [width, height] = EXTENT.map(|size| (size as f32 * scale) as u32);
        let mut viewport = Viewport::new();
        for frame in 0..400 {
            let (device, queue) = (self.gpu.device.clone(), self.gpu.queue.clone());
            viewport.begin_offscreen_test_frame(device, queue, width, height, FORMAT)?;
            viewport.set_scale_factor(scale);
            viewport.render_rsx(tree)?;
            let artifact = record_rendered_frame_for_test(&viewport);
            // The first frame only finds the containers.
            if frame > 0 && is_ready(&artifact) {
                return Ok(artifact);
            }
            let arena = viewport.node_arena();
            let mut containers = artifact.scroll_nodes.clone();
            containers.sort_by_key(|scroll| scroll.parent.is_some());
            for (scroll, offset) in containers.iter().zip(offsets) {
                let id = arena.get(scroll.owner).unwrap().element.stable_id();
                let root = artifact
                    .owner_nodes
                    .iter()
                    .find(|owner| owner.parent.is_none());
                assert!(set_scroll_offset_by_id(
                    arena,
                    root.unwrap().owner,
                    id,
                    (0.0, *offset)
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Err("the resources never got ready".to_owned())
    }
}

/// The scroll offsets put the content fully in view, partly, and out of it.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn scrolled_content_draws_the_same_from_any_offset() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
    let _cleanup = TextGpuCleanup;
    let tree = trees::scrolled();
    let has_all = |artifact: &PaintArtifact| {
        let is_svg = |op: &PaintOp| matches!(op, PaintOp::PreparedSvg(_));
        artifact.ops.iter().any(is_svg)
    };
    for scale in [1.0, 1.5] {
        let mut frames = Vec::new();
        for (outer, inner) in [(0.0, 0.0), (13.0, 7.0), (60.5, 31.25), (150.0, 60.0)] {
            let artifact = renderers.record(&tree, &[outer, inner], scale, has_all)?;
            let label = format!("scrolled by {outer} and {inner}");
            let view = view(scale, [0.0; 2], None);
            let pixels = renderers.draw(&label, &artifact, &view)?;
            let width = view.target_size[0] as usize;
            let drawn = Drawn {
                pixels,
                width,
                scale,
            };
            // Around the container, whose content is taller.
            let around = [[130.0, 5.0], [15.0, 100.0], [245.0, 100.0], [60.0, 215.0]];
            drawn.assert_colors(&label, around.map(|at| (at, linear(PAPER))));
            frames.push(drawn.pixels);
        }
        frames.dedup();
        assert_eq!(frames.len(), 4, "every offset shows something else");
    }
    Ok(())
}

/// The opacity applies once where the boxes overlap. In order, so that later
/// frames find what earlier ones kept.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn boxes_of_a_group_fade_together() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
    let (red, blue) = (mix(RED, PAPER), mix(BLUE, PAPER));
    for scale in [1.0, 1.5, 2.0] {
        for (label, tree) in trees::boxes_in_a_group() {
            let drawn = renderers.draw_tree(label, &tree, scale)?;
            let overlaps = label.contains("overlapping");
            let [shared, right] = if overlaps {
                [blue, linear(PAPER)]
            } else {
                [red, blue]
            };
            drawn.assert_colors(
                label,
                [
                    ([30.0, 25.0], red),
                    ([50.0, 45.0], shared),
                    ([110.0, 60.0], right),
                    ([150.0, 100.0], linear(PAPER)),
                ],
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn overlapping_letters_of_a_group_fade_together() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
    let _cleanup = TextGpuCleanup;
    let faded = mix([180, 20, 60], PAPER);
    for (label, tree) in trees::text_in_a_group() {
        let drawn = renderers.draw_tree(label, &tree, 1.0)?;
        // Above the box, which is 60 pixels down.
        let points = (20..140).flat_map(|x| (20..75).map(move |y| [x as f32, y as f32]));
        let greens: Vec<_> = points.map(|at| drawn.at(at)[1]).collect();
        let darkest = greens.iter().copied().fold(255.0, f32::min);
        assert!((darkest - faded[1]).abs() < 2.0, "{label}: {darkest}");
    }
    Ok(())
}

/// The box is 60 by 50 and hangs 5 pixels to the right of [190, 70] in the
/// plane, which turns by 25 degrees about [160, 130], seen from 600 away.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn an_anchored_box_is_seen_in_the_perspective_of_its_plane_once() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
    let tree = trees::anchored_in_perspective();
    let seen = |[x, y]: [f32; 2]| {
        let (sin, cos) = 25.0_f32.to_radians().sin_cos();
        let (x, y) = (x - 160.0, y - 130.0);
        let nearer = 1.0 + x * sin / 600.0;
        [160.0 + x * cos / nearer, 130.0 + y / nearer]
    };
    for scale in [1.0, 2.0] {
        let drawn = renderers.draw_tree("an anchored box", &tree, scale)?;
        let is_red = |at| drawn.at(at)[1] < 20.0;
        let (left, top, right, bottom) = (195.0, 70.0, 255.0, 120.0);
        for (inside, outside) in [
            ([left + 3.0, 95.0], [left - 3.0, 95.0]),
            ([right - 3.0, 95.0], [right + 3.0, 95.0]),
            ([225.0, bottom - 3.0], [225.0, bottom + 3.0]),
            ([225.0, top + 3.0], [225.0, top - 3.0]),
        ] {
            assert!(is_red(seen(inside)), "{inside:?} at {scale}");
            assert!(!is_red(seen(outside)), "{outside:?} at {scale}");
        }
    }
    Ok(())
}

/// The popup is above what comes after its group, and fades like the group.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_popup_shows_over_what_covers_its_group() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
    let green = [30, 160, 60];
    let drawn = renderers.draw_tree("popup", &trees::popup_of_a_covered_group(), 1.0)?;
    drawn.assert_colors(
        "popup",
        [
            ([40.0, 40.0], mix(RED, PAPER)),
            ([90.0, 65.0], linear(BLUE)),
            ([120.0, 75.0], mix(green, BLUE)),
            ([120.0, 120.0], mix(green, PAPER)),
        ],
    );
    Ok(())
}

/// The clip of the box applies to the box, and not to the shadow it casts.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_clipped_box_shows_its_shadow_when_it_has_one() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
    let with_shadow = exact_self_clip_shadow_artifact();
    let mut without = with_shadow.clone();
    let shadows = without
        .ops
        .iter()
        .take_while(|op| matches!(op, PaintOp::PreparedShadow(_)));
    let shadows = shadows.count();
    without.ops.drain(..shadows);
    without.chunks[0].op_range.end -= shadows;
    let identity = &mut without.chunks[0].payload_identity;
    let PaintPayloadIdentity::PreparedShadows(_, rects) = identity else {
        panic!("a decoration with shadows");
    };
    *identity = PaintPayloadIdentity::PreparedRects(Arc::clone(rects));
    let view = view(2.0, [0.0; 2], None);
    let nothing = [51.0, 102.0, 153.0];
    for (label, artifact, beside) in [
        ("with a shadow", &with_shadow, linear([20, 40, 220])),
        ("without it", &without, nothing),
        ("with it again", &with_shadow, linear([20, 40, 220])),
    ] {
        let drawn = Drawn {
            pixels: renderers.draw(label, artifact, &view)?,
            width: view.target_size[0] as usize,
            scale: view.scale,
        };
        // The box is at [10.25, 12.75, 80, 40], the shadow 3 pixels further
        // left and 4.5 further down.
        drawn.assert_colors(
            label,
            [
                ([50.0, 30.0], linear([220, 40, 30])),
                ([8.5, 30.0], beside),
                ([50.0, 55.0], beside),
                ([95.0, 30.0], nothing),
            ],
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn masks_past_the_stencil_depth_still_mask() -> Result<(), String> {
    // Layout and recording recurse once for each level.
    let thread = std::thread::Builder::new().stack_size(256 * 1024 * 1024);
    let drawn = thread.spawn(|| {
        let gpu = native_gpu_test_context()?;
        let mut renderers = Renderers::new(gpu.as_ref().expect("native graphics context"));
        let tree = trees::deeply_masked();
        for scale in [1.0, 1.5] {
            let drawn = renderers.draw_tree("deep masks", &tree, scale)?;
            // All of it is inside a box of 200 with round corners.
            drawn.assert_colors(
                "deep masks",
                [
                    ([100.0, 100.0], linear(RED)),
                    ([100.0, 3.0], linear(RED)),
                    ([195.0, 100.0], linear(RED)),
                    ([5.0, 5.0], linear(PAPER)),
                    ([195.0, 195.0], linear(PAPER)),
                    ([205.0, 100.0], linear(PAPER)),
                ],
            );
        }
        Ok(())
    });
    drawn.unwrap().join().unwrap()
}
