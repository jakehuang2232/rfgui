use super::super::tests::{add_pass, surface_desc, texture_desc};
use super::*;
use crate::view::frame_graph::slot::{InSlot, OutSlot};
use crate::view::frame_graph::texture_resource::TextureResource;
use crate::view::gpu_paint::{GpuPaintProgram, GpuPaintSource, GpuPaintSourceId};
use crate::view::render_pass::draw_rect_pass::{DrawRectInput, DrawRectOutput, RectPassParams};
use crate::view::render_pass::shadow_module::{
    ShadowModuleSpec, ShadowParams, ShadowShape, draw_shadow,
};
use crate::view::render_pass::texture_composite_pass::{
    TextureCompositeInput, TextureCompositeOutput, TextureCompositeParams,
};

fn new_graph() -> FrameGraph {
    let mut graph = FrameGraph::new();
    graph.set_surface_desc(Some(surface_desc()));
    graph
}

fn declare(graph: &mut FrameGraph) -> TextureHandle {
    let texture = graph.declare_texture::<()>(texture_desc(8));
    texture.handle().unwrap()
}

fn add_target(graph: &mut FrameGraph) -> (TargetId, TextureHandle) {
    let color = declare(graph);
    (graph.add_target(color, [0.0; 4]), color)
}

/// Draws the list into the surface.
fn present(graph: &mut FrameGraph, target: TargetId, color: TextureHandle) {
    graph.place_target(target);
    let source = OutSlot::<TextureResource, ()>::with_handle(color);
    add_pass(graph, move |builder| {
        builder.read_texture(&mut Default::default(), &source);
        builder.write_surface_color(GraphicsColorAttachmentOps::clear([0.0; 4]));
    });
}

fn draw_rect(graph: &mut FrameGraph, target: TargetId) {
    let params = RectPassParams {
        size: [1.0, 1.0],
        fill_color: [1.0; 4],
        opacity: 1.0,
        ..Default::default()
    };
    let rect = DrawRectPass::new(params, DrawRectInput::default(), DrawRectOutput::default());
    graph.draw_rect(target, rect);
}

fn draw_texture(graph: &mut FrameGraph, target: TargetId, source: TextureHandle) {
    let composite = TextureCompositePass::new(
        TextureCompositeParams::default(),
        TextureCompositeInput::from_render_target(
            InSlot::with_handle(source),
            Default::default(),
            Default::default(),
        ),
        TextureCompositeOutput::default(),
    );
    graph.draw_texture(target, composite);
}

fn schedule_graph(graph: &mut FrameGraph) -> Schedule {
    graph.settle_command_lists(&mut Viewport::new());
    graph.set_up_passes().unwrap();
    schedule_again(graph)
}

/// Once more, after something was left out.
fn schedule_again(graph: &mut FrameGraph) -> Schedule {
    graph
        .schedule_drawable(&mut ScheduledCache::default(), &mut Viewport::new())
        .unwrap()
}

fn entries_of(schedule: &Schedule, pass: usize) -> Vec<usize> {
    let ranges = &schedule.plan.passes[pass].entries;
    ranges.iter().cloned().flatten().collect()
}

/// The list passes that run, in order, with the entries each draws.
fn list_passes(schedule: &Schedule) -> Vec<(TargetId, Vec<usize>)> {
    schedule
        .plan
        .order
        .iter()
        .filter_map(|&pass| match schedule.plan.passes[pass].unit {
            Unit::Target(target) => Some((target, entries_of(schedule, pass))),
            Unit::Work(_) => None,
        })
        .collect()
}

fn count_named(graph: &FrameGraph, schedule: &Schedule, name: &str) -> usize {
    schedule
        .plan
        .order
        .iter()
        .filter(|&&pass| graph.scheduled_pass_name(schedule, pass).ends_with(name))
        .count()
}

#[test]
fn a_list_is_one_pass_after_the_child_it_composites() {
    let mut graph = new_graph();
    let (root, root_color) = add_target(&mut graph);
    let (child, child_color) = add_target(&mut graph);
    draw_rect(&mut graph, root);
    draw_texture(&mut graph, root, child_color);
    draw_rect(&mut graph, root);
    draw_rect(&mut graph, child);
    present(&mut graph, root, root_color);

    let schedule = schedule_graph(&mut graph);
    // Entry 0 clears the target.
    assert_eq!(
        list_passes(&schedule),
        [(child, vec![0, 1]), (root, vec![0, 1, 2, 3])]
    );
    assert_eq!(schedule.plan.steps.len(), 3);
}

#[test]
fn only_a_target_whose_commands_need_depth_and_stencil_gets_them() {
    let mut graph = new_graph();
    let (root, root_color) = add_target(&mut graph);
    let (child, child_color) = add_target(&mut graph);
    let (grandchild, grandchild_color) = add_target(&mut graph);
    draw_texture(&mut graph, root, child_color);
    draw_texture(&mut graph, child, grandchild_color);
    draw_rect(&mut graph, grandchild);
    present(&mut graph, root, root_color);

    schedule_graph(&mut graph);
    let attached: Vec<_> = graph
        .command_lists
        .targets
        .iter()
        .map(|list| list.depth_stencil.is_some())
        .collect();
    assert_eq!(attached, [false, false, true]);
}

#[test]
fn a_command_that_cannot_be_drawn_is_left_out_alone() {
    let mut graph = new_graph();
    let (root, root_color) = add_target(&mut graph);
    let (child, child_color) = add_target(&mut graph);
    let never_drawn = declare(&mut graph);
    draw_rect(&mut graph, root);
    draw_texture(&mut graph, root, never_drawn);
    draw_texture(&mut graph, root, TextureHandle(99));
    draw_texture(&mut graph, root, root_color);
    draw_texture(&mut graph, root, child_color);
    // Closes a cycle.
    draw_texture(&mut graph, child, root_color);
    draw_rect(&mut graph, child);
    draw_rect(&mut graph, TargetId(99));
    present(&mut graph, root, root_color);
    // The root is already drawn.
    graph.place_target(root);

    let schedule = schedule_graph(&mut graph);
    assert_eq!(
        list_passes(&schedule),
        [(child, vec![0, 1]), (root, vec![0, 1, 2])]
    );
}

#[test]
fn what_shows_an_incomplete_list_is_incomplete_as_well() {
    let incomplete = |samples_undrawn: bool, shows_outer: bool| {
        let mut graph = new_graph();
        let [root, outer, inner, beside] = [(); 4].map(|()| add_target(&mut graph));
        if shows_outer {
            draw_texture(&mut graph, root.0, outer.1);
        }
        draw_texture(&mut graph, root.0, beside.1);
        draw_texture(&mut graph, outer.0, inner.1);
        draw_rect(&mut graph, beside.0);
        draw_rect(&mut graph, inner.0);
        if samples_undrawn {
            let undrawn = declare(&mut graph);
            draw_texture(&mut graph, inner.0, undrawn);
        }
        present(&mut graph, root.0, root.1);
        let schedule = schedule_graph(&mut graph);
        let order = schedule.plan.order.iter();
        let drawn = order.map(|&pass| schedule.plan.passes[pass].unit);
        let mut incomplete = graph.command_lists.incomplete_textures(drawn);
        incomplete.sort_by_key(|texture| texture.0);
        incomplete
    };
    let [root, outer, inner] = [0, 1, 2].map(TextureHandle);
    assert_eq!(incomplete(false, true), []);
    assert_eq!(incomplete(true, true), [root, outer, inner]);
    // Not drawn at all.
    assert_eq!(incomplete(false, false), [outer, inner]);
}

/// Three lists sample what one pass writes from something missing, and a
/// fourth has nothing to do with it.
#[test]
fn what_leads_to_a_missing_resource_is_left_out_and_nothing_else() {
    let mut graph = new_graph();
    let [root, first, second, beside] = [(); 4].map(|()| add_target(&mut graph));
    let missing = declare(&mut graph);
    let made_from_it = declare(&mut graph);
    let texture = |handle| OutSlot::<TextureResource, ()>::with_handle(handle);
    for (reads, writes) in [(None, missing), (Some(missing), made_from_it)] {
        let pass = super::super::tests::declares(move |builder| {
            builder.order_by_declared_resources();
            if let Some(reads) = reads {
                builder.read_texture(&mut Default::default(), &texture(reads));
            }
            builder.write_color(
                &texture(writes),
                GraphicsColorAttachmentOps::clear([0.0; 4]),
            );
        });
        graph.add_generator(pass);
    }
    for (list, _) in [first, second, root] {
        draw_texture(&mut graph, list, made_from_it);
        draw_rect(&mut graph, list);
    }
    for (_, shown) in [first, second, beside] {
        draw_texture(&mut graph, root.0, shown);
    }
    draw_rect(&mut graph, beside.0);
    present(&mut graph, root.0, root.1);
    let schedule = schedule_graph(&mut graph);
    let all = [(first.0, vec![0, 1, 2]), (second.0, vec![0, 1, 2])];
    assert_eq!(list_passes(&schedule)[..2], all);

    let mut viewport = Viewport::new();
    let mut leave_out = |graph: &mut FrameGraph, schedule: &Schedule, texture| {
        let failure = AllocationFailure {
            resource: ResourceHandle::Texture(texture),
            label: None,
            readers: Vec::new(),
            writers: Vec::new(),
            reason: AllocationFailureReason::Creation(CreationError::OutOfMemory),
        };
        graph.leave_out_unavailable(&[failure], schedule, &mut viewport)
    };
    assert!(leave_out(&mut graph, &schedule, missing));
    let schedule = schedule_again(&mut graph);
    let left = [first.0, second.0, beside.0].map(|list| (list, vec![0, 1]));
    let passes = list_passes(&schedule);
    assert_eq!(passes[..3], left);
    assert_eq!(passes[3], (root.0, vec![0, 1, 2, 3, 4]));
    let works = schedule.plan.order.iter();
    let works = works.filter(|&&pass| matches!(schedule.plan.passes[pass].unit, Unit::Work(_)));
    assert_eq!(works.count(), 1, "only the present pass");

    // Without its own target a list is missing as a whole.
    assert!(leave_out(&mut graph, &schedule, first.1));
    let schedule = schedule_again(&mut graph);
    assert_eq!(list_passes(&schedule).len(), 3);
    // Nothing can be left out for the root.
    assert!(!leave_out(&mut graph, &schedule, root.1));
}

#[test]
fn a_shadow_template_is_generated_once_and_not_while_it_is_resident() {
    let build = |resident| {
        let mut graph = new_graph();
        graph.set_resident_shadow_templates(resident);
        let (root, root_color) = add_target(&mut graph);
        let (child, child_color) = add_target(&mut graph);
        for (target, x) in [(root, 0.0), (child, 40.0), (root, 80.0)] {
            let spec = ShadowModuleSpec {
                shape: ShadowShape::rounded_rect(x, 30.0, 300.0, 200.0, 12.0),
                params: ShadowParams {
                    blur_radius: 10.0,
                    ..Default::default()
                },
                scale_factor: 1.0,
                pass_context: Default::default(),
                output: Default::default(),
            };
            assert!(draw_shadow(&mut graph, target, &spec));
        }
        draw_texture(&mut graph, root, child_color);
        present(&mut graph, root, root_color);
        graph
    };

    let mut cold = build(FxHashSet::default());
    let schedule = schedule_graph(&mut cold);
    assert_eq!(count_named(&cold, &schedule, "ShadowFillPass"), 1);
    assert!(count_named(&cold, &schedule, "BlurStagePass") > 0);
    assert_eq!(count_named(&cold, &schedule, "ClearPass"), 0);

    let mut warm = build(cold.shadow_templates.declared.keys().copied().collect());
    let schedule = schedule_graph(&mut warm);
    assert_eq!(count_named(&warm, &schedule, "ShadowFillPass"), 0);
    assert_eq!(count_named(&warm, &schedule, "BlurStagePass"), 0);
    assert_eq!(list_passes(&schedule).len(), 2);
}

#[test]
fn a_gpu_source_is_generated_once_and_not_while_it_can_be_reused() {
    let program = GpuPaintProgram::new(
        "@vertex fn vs_main(@location(0) p: vec2<f32>) -> @builtin(position) vec4<f32> {
            return vec4(p, 0.0, 1.0);
        }
        struct U { color: vec4<f32> }
        @group(0) @binding(0) var<uniform> u: U;
        @fragment fn fs_main() -> @location(0) vec4<f32> { return u.color; }"
            .into(),
        8,
        wgpu::VertexStepMode::Vertex,
        [wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 0,
            shader_location: 0,
        }]
        .into(),
    )
    .unwrap();
    let id = GpuPaintSourceId::new();
    let source = GpuPaintSource::new(
        id,
        1,
        [8, 1],
        1.0,
        program,
        [0; 16].into(),
        [0; 24].into(),
        3,
        1,
    )
    .unwrap();
    let count_sources = |reusable: &[u64]| {
        let mut graph = new_graph();
        graph.set_reusable_gpu_paint_sources(reusable.iter().copied().collect());
        let (root, root_color) = add_target(&mut graph);
        for _ in 0..2 {
            source.draw(&mut graph, root, Default::default(), Default::default());
        }
        present(&mut graph, root, root_color);
        let schedule = schedule_graph(&mut graph);
        assert_eq!(list_passes(&schedule), [(root, vec![0, 1, 2])]);
        count_named(&graph, &schedule, "SourcePass")
    };
    assert_eq!(count_sources(&[]), 1);
    assert_eq!(count_sources(&[id.get()]), 0);
}
