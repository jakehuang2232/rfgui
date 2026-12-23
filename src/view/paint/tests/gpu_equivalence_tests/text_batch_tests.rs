//! Texts that share a draw.
use super::command_list_tests::{Lists, render_lists};
use super::rect_instancing_tests::{TextGpuCleanup, rect_in, text_params};
use super::*;
use crate::ui::UiWorkProfile;
use crate::view::frame_graph::render_command::DrawText;
use crate::view::frame_graph::texture_resource::TextureHandle;
use crate::view::paint::tests::scene_tests::Random;
use crate::view::render_pass::render_target::GraphicsPassScissor;
use crate::view::render_pass::text_pass::TextPassPreparedParams;

const BACKGROUND: [f32; 4] = [0.2, 0.4, 0.6, 1.0];

struct Scene {
    lists: Lists,
    root: TargetId,
    color: TextureHandle,
    /// Keeps every command apart from the ones around it.
    apart: bool,
}

impl Scene {
    fn new(apart: bool) -> Self {
        let mut lists = Lists(FrameGraph::new());
        let (root, color) = lists.target(BACKGROUND);
        Self {
            lists,
            root,
            color,
            apart,
        }
    }

    fn rect(&mut self, rect: DrawRectPass) {
        self.lists.0.draw_rect(self.root, rect);
        self.separate();
    }

    fn text(&mut self, params: TextPassPreparedParams, pass_context: GraphicsPassContext) {
        let text = DrawText {
            params: Arc::new(params),
            origin_translation: Default::default(),
            pass_context,
        };
        self.lists.0.draw_text(self.root, text);
        self.separate();
    }

    /// Draws nothing, over everything: no text may wait for one behind it.
    fn separate(&mut self) {
        if self.apart {
            let rect = rect_in(pass_context(), [0.0, 0.0], [64.0, 64.0], [0.0; 4]);
            self.lists.0.draw_rect(self.root, rect);
        }
    }

    fn render(self, gpu: &NativeGpu) -> Result<(Vec<u8>, UiWorkProfile), String> {
        render_lists(self.lists.0, self.root, self.color, gpu)
    }
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_texts_of_separate_rows_share_a_draw() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let _cleanup = TextGpuCleanup;
    let draws = |rows: usize| -> Result<_, String> {
        let mut scene = Scene::new(false);
        for row in 0..rows {
            let y = row as f32 * 20.0;
            let background = [0.1 * row as f32, 0.0, 0.0, 1.0];
            scene.rect(rect_in(pass_context(), [0.0, y], [64.0, 18.0], background));
            let blue = [0, 0, 255, 255];
            let text = text_params("MM", blue, [2.0, y + 1.0], [30.0, 16.0]);
            scene.text(text, pass_context());
            let green = [0.0, 1.0, 0.0, 1.0];
            let button = rect_in(pass_context(), [36.0, y + 2.0], [24.0, 14.0], green);
            scene.rect(button);
        }
        // Covers most of the first text. Its own edges are antialiased.
        let red = [1.0, 0.0, 0.0, 1.0];
        scene.rect(rect_in(pass_context(), [2.0, 1.0], [24.0, 16.0], red));
        let (pixels, work) = scene.render(gpu)?;
        for (x, y) in (4..24).flat_map(|x| (3..15).map(move |y| (x, y))) {
            let at = (y * 64 + x) * 4;
            assert_eq!(pixels[at..at + 3], [255, 0, 0], "the cover at ({x},{y})");
        }
        Ok((work.draw_calls, work.rect_instances))
    };
    assert_eq!(draws(1)?, (3, 3), "rectangles, text and the cover");
    assert_eq!(draws(3)?, (3, 7), "as many for more rows");
    Ok(())
}

/// Anything may overlap anything, so most orders matter.
fn draw_random(scene: &mut Scene, random: &mut Random) {
    let mut clipped = false;
    for _ in 0..24 {
        let position = [random.below(56) as f32 - 4.0, random.below(56) as f32 - 4.0];
        let mut context = pass_context();
        context.stencil_clip_id = clipped.then_some(1);
        if random.one_in(4) {
            context.scissor_rect = Some(GraphicsPassScissor::Logical([8, 8, 40, 40]));
        }
        match random.below(7) {
            0..=2 => {
                let color = [random.below(256) as u8, 255, random.below(256) as u8, 160];
                // The long one keeps its glyphs in a buffer of its own.
                let text = match random.below(4) {
                    0 => "Mil ".repeat(48),
                    _ => "Mi".repeat(1 + random.below(3)),
                };
                let size = [
                    8.0 + random.below(40) as f32,
                    14.0 + random.below(20) as f32,
                ];
                scene.text(text_params(&text, color, position, size), context);
            }
            3..=5 => {
                let channel = random.below(256) as f32 / 255.0;
                let alpha = [1.0, 0.5][random.below(2)];
                let size = [1.0 + random.below(24) as f32, 1.0 + random.below(24) as f32];
                scene.rect(rect_in(context, position, size, [channel, 0.0, 1.0, alpha]));
            }
            _ => {
                let mut mask = rect_in(pass_context(), [16.0, 4.0], [32.0, 48.0], [0.0; 4]);
                if clipped {
                    mask.set_stencil_decrement(1);
                } else {
                    mask.set_stencil_increment(0);
                }
                clipped = !clipped;
                scene.rect(mask);
            }
        }
    }
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn native_texts_look_the_same_whether_they_share_draws() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().expect("native graphics context");
    let _cleanup = TextGpuCleanup;
    let mut saved = 0;
    for seed in 1..=40 {
        let render = |apart| {
            let mut scene = Scene::new(apart);
            draw_random(&mut scene, &mut Random(seed));
            scene.render(gpu)
        };
        let (expected, apart) = render(true)?;
        let (pixels, together) = render(false)?;
        let differing = std::iter::zip(pixels.chunks(4), expected.chunks(4))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(differing, 0, "seed {seed}");
        saved += apart.draw_calls - together.draw_calls;
    }
    assert!(saved > 200, "{saved} draws saved");
    Ok(())
}
