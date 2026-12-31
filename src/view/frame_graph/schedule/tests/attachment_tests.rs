use super::*;
use crate::view::frame_graph::schedule::attachment_ops::RenderPassOps;
use crate::view::frame_graph::schedule::values::ClearValues;

const STORE: AttachmentStoreOp = AttachmentStoreOp::Store;
const DISCARD: AttachmentStoreOp = AttachmentStoreOp::Discard;

/// The operations of the render pass that runs `pass`.
fn ops_of(schedule: &Schedule, pass: usize) -> &RenderPassOps {
    schedule
        .plan
        .steps
        .iter()
        .find_map(|step| match step {
            ExecuteStep::Render(group) if group.passes.contains(&pass) => Some(&group.ops),
            _ => None,
        })
        .expect("the pass runs in a render pass")
}

/// What the render pass that starts with `pass` clears to.
fn clear_values_of(schedule: &Schedule, pass: usize) -> &ClearValues {
    let mut steps = steps(schedule).into_iter();
    let step = steps.position(|passes| passes[0] == pass);
    &schedule.clear_values[step.expect("a render pass starts with the pass")]
}

/// How a render pass stores its color, depth and stencil.
fn stores(ops: &RenderPassOps) -> [AttachmentStoreOp; 3] {
    let depth_stencil = ops.depth_stencil.expect("depth/stencil is attached");
    [
        ops.colors[0].store_op,
        depth_stencil.depth.expect("depth is attached").store_op,
        depth_stencil.stencil.expect("stencil is attached").store_op,
    ]
}

#[test]
fn contents_are_stored_only_for_later_readers() {
    let schedule_with = |color_is_read: bool| {
        let mut scene = Scene::new();
        let color = scene.transient(color_desc());
        let depth = scene.transient(depth_stencil_desc());
        let alone = |work: Work| {
            ListEntry::Command(Box::new(work.with_permits(Permits::ORDER_BY_RESOURCES)))
        };
        scene.target(
            ROOT,
            color,
            Some(depth),
            vec![
                alone(draw(1, WRITE, READ)),
                alone(draw(2, READ, WRITE)),
                alone(draw(3, READ, READ).requested()),
            ],
        );
        let mut sequence = vec![SequenceItem::Target(ROOT)];
        if color_is_read {
            let reader = compute(4).reads(color, ResourceUsage::SampledRead);
            sequence.push(SequenceItem::Pass(reader.requested()));
        }
        scene.sequence(sequence);
        (scene.schedule(), depth)
    };

    let (schedule, depth) = schedule_with(true);
    // Changing the stencil is a write, so the next pass depends on it.
    assert_eq!(
        versions(&schedule.plan.passes[1], depth),
        (Some(1), Some(2))
    );
    assert_eq!(versions(&schedule.plan.passes[2], depth), (Some(2), None));
    // Nothing needs the depth, or a stencil that nothing has written to.
    assert_eq!(stores(ops_of(&schedule, 0)), [STORE, DISCARD, DISCARD]);
    assert_eq!(stores(ops_of(&schedule, 1)), [STORE, DISCARD, STORE]);
    assert_eq!(stores(ops_of(&schedule, 2)), [STORE, DISCARD, DISCARD]);

    let (schedule, _) = schedule_with(false);
    assert_eq!(stores(ops_of(&schedule, 1)), [STORE, DISCARD, STORE]);
    assert_eq!(stores(ops_of(&schedule, 2)), [DISCARD, DISCARD, DISCARD]);
}

/// Only then can the device go without memory for it.
#[test]
fn a_depth_stencil_is_scratch_while_one_render_pass_of_a_target_has_it_alone() {
    let is_scratch = |permits: Permits, reader: Option<fn(ResourceId, ResourceId) -> Work>| {
        let mut scene = Scene::new();
        let color = scene.persistent(color_desc());
        let depth = scene.transient(depth_stencil_desc());
        let commands = [draw(1, WRITE, WRITE), draw(2, READ, READ).requested()];
        let entries = commands.map(|work| ListEntry::Command(Box::new(work.with_permits(permits))));
        scene.target(ROOT, color, Some(depth), entries.into());
        let mut sequence = vec![SequenceItem::Target(ROOT)];
        sequence.extend(reader.map(|reader| SequenceItem::Pass(reader(color, depth).requested())));
        scene.sequence(sequence);
        let schedule = scene.schedule();
        let spans = &schedule.plan.resource_spans;
        let scratch: Vec<_> = spans.iter().filter(|span| span.is_scratch).collect();
        assert!(scratch.iter().all(|span| span.resource == depth));
        !scratch.is_empty()
    };
    assert!(is_scratch(FREE, None));
    // The second render pass loads what the first one left.
    assert!(!is_scratch(Permits::ORDER_BY_RESOURCES, None));
    assert!(!is_scratch(
        FREE,
        Some(|_, depth| compute(3).reads(depth, ResourceUsage::SampledRead))
    ));
}

/// The first two entries are drawn, then `work`, and then the last ones.
fn schedule_split_by(work: Work, entries: [ListEntry; 4]) -> (Schedule, ResourceId) {
    let mut scene = Scene::new();
    let color = scene.transient(color_desc());
    let depth = scene.transient(depth_stencil_desc());
    let mut entries = entries.to_vec();
    let barrier = work.with_permits(Permits::empty()).requested();
    entries.insert(2, ListEntry::Command(Box::new(barrier)));
    scene.target(ROOT, color, Some(depth), entries);
    let present = SequenceItem::Pass(present(10, color));
    scene.sequence(vec![SequenceItem::Target(ROOT), present]);
    (scene.schedule(), depth)
}

#[test]
fn a_split_target_keeps_its_stencil_only_inside_a_mask() {
    let plain = |stencil, mask| ListEntry::Plain {
        depth: READ,
        stencil,
        mask,
    };
    let opens = plain(WRITE, Some(MaskChange::Opens));
    let closes = plain(WRITE, Some(MaskChange::Closes));
    let opaque = ListEntry::Plain {
        depth: WRITE,
        stencil: READ,
        mask: None,
    };
    let split = |entries| {
        let (schedule, depth) = schedule_split_by(compute(9), entries);
        assert_eq!(steps(&schedule), [[0], [1], [2], [3]]);
        let ops = [0, 2].map(|pass| ops_of(&schedule, pass).clone());
        assert_eq!(stores(&ops[0])[1], DISCARD, "the depth");
        let values = &schedule.clear_values[2];
        assert_eq!((values.depth, values.stencil), (1.0, 0));
        let spans = &schedule.plan.resource_spans;
        let is_scratch = spans
            .iter()
            .any(|span| span.resource == depth && span.is_scratch);
        (stores(&ops[0])[2], is_scratch)
    };
    let outside = [
        opens.clone(),
        closes.clone(),
        opaque.clone(),
        opaque.clone(),
    ];
    assert_eq!(split(outside), (DISCARD, true));
    let inside = [opaque, opens, plain(READ, None), closes];
    assert_eq!(split(inside), (STORE, false));
}

#[test]
fn a_target_is_cleared_at_its_first_use() {
    let mut scene = Scene::new();
    // What an earlier frame left in it must not show through.
    let color = scene.persistent(color_desc());
    let depth = scene.transient(depth_stencil_desc());
    scene.target(
        ROOT,
        color,
        Some(depth),
        vec![
            ListEntry::Command(Box::new(draw(1, None, None))),
            ListEntry::Command(Box::new(draw(2, READ, READ).requested())),
        ],
    );
    scene.sequence(vec![SequenceItem::Target(ROOT)]);
    let schedule = scene.schedule();

    let first = ops_of(&schedule, 0);
    assert_eq!(first.colors[0].load_op, AttachmentLoadOp::Clear(()));
    assert_eq!(clear_values_of(&schedule, 0).color(0), [0.0; 4]);
    let second = ops_of(&schedule, 1);
    assert_eq!(second.colors[0].load_op, AttachmentLoadOp::Load);
    let attached = second.depth_stencil.unwrap();
    let clear_values = clear_values_of(&schedule, 1);
    assert_eq!(attached.depth.unwrap().load_op, AttachmentLoadOp::Clear(()));
    assert_eq!(clear_values.depth, 1.0);
    assert_eq!(
        attached.stencil.unwrap().load_op,
        AttachmentLoadOp::Clear(())
    );
    assert_eq!(clear_values.stencil, 0);
}

#[test]
fn multisampled_contents_resolve_when_sampled_and_at_the_end() {
    let mut scene = Scene::new();
    let color = scene.transient(color_desc().with_sample_count(4));
    let sampled = ResourceUsage::SampledRead;
    let alone = Permits::ORDER_BY_RESOURCES;
    scene.target(
        ROOT,
        color,
        None,
        vec![
            ListEntry::Command(Box::new(draw(1, None, None))),
            ListEntry::Command(Box::new(compute(2).reads(color, sampled).requested())),
            ListEntry::Command(Box::new(draw(3, None, None).with_permits(alone))),
            ListEntry::Command(Box::new(draw(4, None, None).with_permits(alone))),
        ],
    );
    scene.sequence(vec![
        SequenceItem::Target(ROOT),
        SequenceItem::Pass(compute(5).reads(color, sampled).requested()),
    ]);
    let schedule = scene.schedule();

    let ends = [0, 2, 3].map(|pass| {
        let color = ops_of(&schedule, pass).colors[0];
        (color.store_op, color.resolve)
    });
    assert_eq!(ends, [(STORE, true), (STORE, false), (STORE, true)]);
}

#[test]
fn merged_passes_begin_like_the_first_and_end_like_the_last() {
    let mut scene = Scene::new();
    let color = scene.transient(color_desc());
    let depth = scene.transient(depth_stencil_desc());
    let pass = |id, ops, load_op| {
        let store_op = STORE;
        let mut work = color_pass(id, color, ops)
            .writes(depth, WriteAccess::Depth { load_op, store_op })
            .requested();
        // Has to run, but what it draws stays inside the graph.
        work.desc.side_effects = SideEffects::OPAQUE_TO_GRAPH;
        SequenceItem::Pass(work)
    };
    let clear_depth = AttachmentLoadOp::Clear(0.5);
    scene.sequence(vec![
        pass(0, clear(), clear_depth),
        pass(1, load(), AttachmentLoadOp::Load),
        pass(2, load(), AttachmentLoadOp::Load),
        pass(3, clear(), clear_depth),
    ]);
    let schedule = scene.schedule();

    // The last pass clears, so it cannot continue the render pass before it.
    assert_eq!(steps(&schedule), vec![vec![0, 1, 2], vec![3]]);
    let merged = ops_of(&schedule, 0);
    let clear_values = clear_values_of(&schedule, 0);
    let color = merged.colors[0].load_op;
    assert_eq!(color.map(|()| clear_values.color(0)), clear().load_op);
    let merged_depth = merged.depth_stencil.unwrap().depth.unwrap();
    let depth = merged_depth.load_op;
    assert_eq!(depth.map(|()| clear_values.depth), clear_depth);
    assert_eq!(merged_depth.store_op, DISCARD);
}
