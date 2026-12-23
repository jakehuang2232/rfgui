use super::rect::Rects;
use super::*;
use crate::view::frame_graph::schedule::command::EffectSet;
use crate::view::render_pass::DrawRectPass;
use crate::view::render_pass::RectRenderMode;
use crate::view::render_pass::draw_rect_pass::{DrawRectInput, DrawRectOutput, RectPassParams};

fn rect(change: impl FnOnce(&mut DrawRectPass)) -> RenderCommandDesc {
    let mut rect = DrawRectPass::new(
        RectPassParams {
            position: [10.0, 20.0],
            size: [100.0, 50.0],
            fill_color: [1.0, 0.0, 0.0, 1.0],
            opacity: 1.0,
            ..Default::default()
        },
        DrawRectInput::default(),
        DrawRectOutput::default(),
    );
    change(&mut rect);
    let mut rect = rect.into_run_rect();
    rect.inherit_stencil_clip_if_needed();
    Rects::describe(&rect, true)
}

#[test]
fn a_rectangle_that_changes_the_stencil_declares_the_write() {
    let access = |desc: RenderCommandDesc| match desc.resources.target {
        CommandTarget::Inherited { depth, stencil } => (depth, stencil),
        other => panic!("{other:?}"),
    };
    let read = Some(TextureAspectState::Read);
    let write = Some(TextureAspectState::Write);
    assert_eq!(access(rect(|rect| rect.set_stencil_test(1))), (read, read));
    assert_eq!(
        access(rect(|rect| rect.set_stencil_increment(0))),
        (read, write)
    );
    assert_eq!(
        access(rect(|rect| rect.set_stencil_decrement(1))),
        (read, write)
    );
    assert_eq!(
        access(rect(|rect| rect.set_opaque_depth_order(0))),
        (write, read)
    );
}

#[test]
fn a_command_may_merge_but_not_move() {
    let desc = rect(|_| {});
    assert_eq!(desc.permits, Permits::MERGE | Permits::ORDER_BY_RESOURCES);
    assert!(desc.retargetable);
    assert_eq!(
        desc.absorbs,
        EffectSet::TRANSLATE | EffectSet::RECT_CLIP | EffectSet::OPACITY
    );
    assert_eq!(desc.bounds, Some(Rect::new(10.0, 20.0, 100.0, 50.0)));
}

#[test]
fn an_opaque_region_keeps_clear_of_corners_borders_and_clips() {
    let region = |change: &dyn Fn(&mut DrawRectPass)| rect(|rect| change(rect)).opaque_region;
    assert_eq!(region(&|_| {}), Some(Rect::new(10.0, 20.0, 100.0, 50.0)));
    assert_eq!(
        region(&|rect| rect.set_border_radius(8.0)),
        Some(Rect::new(18.0, 20.0, 84.0, 50.0))
    );
    assert_eq!(
        region(&|rect| {
            rect.set_border_width(2.0);
            rect.set_render_mode(RectRenderMode::FillOnly);
        }),
        Some(Rect::new(12.0, 22.0, 96.0, 46.0))
    );
    assert_eq!(
        region(&|rect| rect.set_scissor_rect(Some([0, 0, 30, 30]))),
        Some(Rect::new(10.0, 20.0, 20.0, 10.0))
    );
    assert_eq!(region(&|rect| rect.set_stencil_test(1)), None);
}

#[test]
fn a_translucent_rectangle_covers_nothing_completely() {
    let translucent = |fill_alpha, opacity, border_alpha| {
        let rect = DrawRectPass::new(
            RectPassParams {
                size: [10.0, 10.0],
                fill_color: [1.0, 0.0, 0.0, fill_alpha],
                opacity,
                border_widths: [1.0; 4],
                border_color: [0.0, 0.0, 0.0, border_alpha],
                ..Default::default()
            },
            DrawRectInput::default(),
            DrawRectOutput::default(),
        );
        Rects::describe(&rect.into_run_rect(), true).opaque_region
    };
    assert!(translucent(1.0, 1.0, 1.0).is_some());
    assert_eq!(translucent(0.5, 1.0, 1.0), None);
    assert_eq!(translucent(1.0, 0.5, 1.0), None);
    assert_eq!(translucent(1.0, 1.0, 0.5), None);
}

#[test]
fn a_long_rectangle_array_is_kept_while_frames_need_it() {
    let mut buffers = RectBuffers::default();
    // The capacity each list starts with in a frame that draws these many.
    let mut frame = |rects: [usize; 2]| {
        let mut index = 0;
        let mut lists = rects.map(|_| {
            index += 1;
            CommandList::new(TextureHandle(0), [0.0; 4], buffers.take(index - 1))
        });
        let capacities = [0, 1].map(|list: usize| lists[list].rects.capacity());
        for (list, rects) in lists.iter_mut().zip(rects) {
            for _ in 0..rects {
                list.draw_rect(DrawRectPass::new(
                    RectPassParams::default(),
                    DrawRectInput::default(),
                    DrawRectOutput::default(),
                ));
            }
        }
        buffers.reclaim(&mut lists);
        assert!(lists.iter().all(|list| list.rects.is_empty()));
        capacities
    };
    const LONG: usize = 8000;
    assert_eq!(frame([10, LONG]), [0, 0]);
    let [short, long] = frame([0, 0]);
    assert!(short == 0 && long >= LONG);
    // Nothing was drawn in between, which says nothing about the need.
    assert_eq!(frame([10, LONG]), [0, long]);
    assert_eq!(frame([10, 10]), [0, long]);
    assert_eq!(frame([10, 10]), [0, 0]);
}
