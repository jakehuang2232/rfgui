use super::*;
use crate::view::frame_graph::schedule::declare::{DeclaredRead, declare};
use crate::view::frame_graph::schedule::outline::Outline;
use crate::view::frame_graph::schedule::summary::ListSummary;

/// The root draws a background, the child blurs what is there so far, and the
/// root composites the result.
fn backdrop_scene() -> (Scene, ResourceId) {
    let mut scene = Scene::new();
    let root = scene.transient(color_desc());
    let blur = scene.transient(color_desc());
    scene.target(
        ROOT,
        root,
        None,
        vec![
            ListEntry::Command(Box::new(draw(1, None, None))),
            ListEntry::Composite {
                child: CHILD,
                work: Box::new(draw(2, None, None)),
            },
        ],
    );
    scene.target(
        CHILD,
        blur,
        None,
        vec![ListEntry::Command(Box::new(
            draw(3, None, None).reads(root, ResourceUsage::SampledRead),
        ))],
    );
    scene.sequence(vec![
        SequenceItem::Target(ROOT),
        SequenceItem::Pass(present(4, root)),
    ]);
    (scene, root)
}

#[test]
fn reading_a_target_while_it_is_drawn_splits_it() {
    let (scene, root) = backdrop_scene();
    let schedule = scene.schedule();

    let units: Vec<_> = schedule.plan.passes.iter().map(|pass| pass.unit).collect();
    assert_eq!(
        units,
        [
            Unit::Target(ROOT),
            Unit::Target(CHILD),
            Unit::Target(ROOT),
            Unit::Work(WorkId(4)),
        ]
    );
    assert_eq!(versions(&schedule.plan.passes[0], root), (None, Some(1)));
    assert_eq!(versions(&schedule.plan.passes[1], root), (Some(1), None));
    assert_eq!(versions(&schedule.plan.passes[2], root), (Some(1), Some(2)));
    assert_eq!(versions(&schedule.plan.passes[3], root), (Some(2), None));
    assert_eq!(steps(&schedule), [[0], [1], [2], [3]]);
}

#[test]
fn the_read_graph_places_each_read_among_the_writes() {
    let (scene, root) = backdrop_scene();
    let outline = Outline::new(&scene.input, |list| Rc::new(ListSummary::of(&list.entries)));
    let index = InputIndex::new(&outline).unwrap();
    let declaration = declare(&index).unwrap();

    let reads: Vec<_> = declaration
        .reads
        .reads
        .iter()
        .filter(|read| read.resource == root)
        .copied()
        .collect();
    let read = |reader, item, writes_before| DeclaredRead {
        reader,
        item,
        resource: root,
        writes_before,
    };
    assert_eq!(
        reads,
        [
            read(Unit::Target(CHILD), 1, 1),
            read(Unit::Work(WorkId(4)), 3, 2),
        ]
    );
    assert!(declaration.reads.reads_intermediate(&reads[0]));
    assert!(!declaration.reads.reads_intermediate(&reads[1]));
    assert_eq!(declaration.reads.writer_of(&reads[0]), Some(0));
    assert_eq!(declaration.items[0].entries(), 0..1);
    assert_eq!(declaration.reads.writer_of(&reads[1]), Some(2));
}

#[test]
fn work_between_two_commands_splits_their_pass_only_on_a_conflict() {
    let split_by = |between: fn(Work, ResourceId, ResourceId, ResourceId) -> Work| {
        let mut scene = Scene::new();
        let root = scene.transient(color_desc());
        let shared = scene.buffer();
        let unrelated = scene.buffer();
        let command = |id| draw(id, None, None).reads(shared, ResourceUsage::UniformRead);
        let between = between(compute(2).requested(), root, shared, unrelated);
        scene.target(
            ROOT,
            root,
            None,
            vec![
                ListEntry::Command(Box::new(command(1))),
                ListEntry::Command(Box::new(between)),
                ListEntry::Command(Box::new(command(3))),
            ],
        );
        scene.sequence(vec![
            SequenceItem::Target(ROOT),
            SequenceItem::Pass(present(4, root)),
        ]);
        split(&scene.schedule(), ROOT)
    };

    let reads_target = split_by(|work, root, _, _| work.reads(root, ResourceUsage::SampledRead));
    assert_eq!(reads_target, [[0], [2]]);
    let overwrites_input = split_by(|work, _, shared, _| {
        let access = WriteAccess::Storage {
            keeps_contents: false,
        };
        work.writes(shared, access)
    });
    assert_eq!(overwrites_input, [[0], [2]]);
    let touches_neither =
        split_by(|work, _, _, unrelated| work.reads(unrelated, ResourceUsage::StorageRead));
    assert_eq!(touches_neither, [[0, 2]]);
}

#[test]
fn a_render_pass_never_reads_what_it_wrote_to_storage() {
    let mut scene = Scene::new();
    let storage = scene.buffer();
    let access = WriteAccess::Storage {
        keeps_contents: true,
    };
    scene.target(
        ROOT,
        ResourceId::SurfaceColor,
        None,
        vec![
            ListEntry::Command(Box::new(draw(1, None, None).writes(storage, access))),
            ListEntry::Command(Box::new(
                draw(2, None, None).reads(storage, ResourceUsage::VertexRead),
            )),
        ],
    );
    scene.sequence(vec![SequenceItem::Target(ROOT)]);

    // The passes are adjacent and have the same attachments, and still must
    // not be merged back.
    assert_eq!(steps(&scene.schedule()), [[0], [1]]);
}

#[test]
fn attachments_split_passes_and_batch_keys_do_not() {
    let mut scene = Scene::new();
    let root = scene.transient(color_desc());
    let depth = scene.transient(depth_stencil_desc());
    let mut entries = vec![ListEntry::Clear(TargetClear {
        color: Some([0.0; 4]),
        depth: Some(1.0),
        stencil: Some(0),
    })];
    for (id, batch) in [(1, 7), (2, 8)] {
        let mut work = draw(id, READ, WRITE);
        work.desc.batch = Some(BatchKey(batch));
        entries.push(ListEntry::Command(Box::new(work)));
    }
    entries.push(ListEntry::Command(Box::new(draw(3, READ, None))));
    scene.target(ROOT, root, Some(depth), entries);
    scene.sequence(vec![
        SequenceItem::Target(ROOT),
        SequenceItem::Pass(present(4, root)),
    ]);

    let expected: [&[usize]; 2] = [&[0, 1, 2], &[3]];
    assert_eq!(split(&scene.schedule(), ROOT), expected);
}

#[test]
fn a_barrier_splits_targets_it_does_not_touch_until_it_is_culled() {
    let schedule_with = |barrier: Work| {
        let mut scene = Scene::new();
        scene.target(
            ROOT,
            ResourceId::SurfaceColor,
            None,
            vec![
                ListEntry::Command(Box::new(draw(1, None, None))),
                ListEntry::Command(Box::new(barrier.with_permits(Permits::empty()))),
                ListEntry::Command(Box::new(draw(3, None, None))),
            ],
        );
        scene.sequence(vec![SequenceItem::Target(ROOT)]);
        scene.schedule()
    };

    let needed = schedule_with(compute(2).requested());
    assert_eq!(needed.structure.constraints.barriers, [1]);
    assert_eq!(steps(&needed), [[0], [1], [2]]);

    let unneeded = schedule_with(compute(2));
    assert_eq!(unneeded.structure.culled, [1]);
    assert!(unneeded.structure.constraints.barriers.is_empty());
    assert_eq!(steps(&unneeded), [[0, 2]]);
}

#[test]
fn work_without_permits_runs_alone_in_declaration_order() {
    let mut scene = Scene::new();
    let uniform = scene.buffer();
    let custom = |id, x| {
        let mut work = draw(id, None, None)
            .with_permits(Permits::empty())
            .reads(uniform, ResourceUsage::UniformRead);
        work.desc.bounds = Some(crate::ui::Rect::new(x, 0.0, 10.0, 10.0));
        work
    };
    scene.target(
        ROOT,
        ResourceId::SurfaceColor,
        None,
        vec![
            ListEntry::Command(Box::new(custom(1, 0.0))),
            ListEntry::Command(Box::new(custom(2, 50.0))),
        ],
    );
    let external = color_pass(3, ResourceId::SurfaceColor, load()).with_permits(Permits::empty());
    scene.sequence(vec![
        SequenceItem::Target(ROOT),
        SequenceItem::Pass(external),
    ]);
    let schedule = scene.schedule();

    assert_eq!(schedule.structure.constraints.barriers, [0, 1, 2]);
    assert_eq!(steps(&schedule), [[0], [1], [2]]);
}

#[test]
fn plain_drawing_is_scheduled_like_the_command_it_stands_for() {
    let passes = |entry: fn(u64, Option<TextureAspectState>) -> ListEntry| {
        let mut scene = Scene::new();
        let root = scene.transient(color_desc());
        let depth_stencil = scene.transient(depth_stencil_desc());
        let barrier = draw(3, READ, READ).with_permits(Permits::empty());
        let entries = vec![
            ListEntry::Clear(TargetClear {
                color: Some([0.0; 4]),
                depth: Some(1.0),
                stencil: Some(0),
            }),
            entry(1, READ),
            entry(2, WRITE),
            ListEntry::Command(Box::new(barrier)),
            entry(4, READ),
            entry(5, READ),
        ];
        scene.target(ROOT, root, Some(depth_stencil), entries);
        scene.sequence(vec![
            SequenceItem::Target(ROOT),
            SequenceItem::Pass(present(6, root)),
        ]);
        let plan = scene.schedule().plan;
        let passes = plan.passes.iter();
        let passes = passes.map(|pass| (pass.entries.clone(), pass.attachments.clone()));
        passes.collect::<Vec<_>>()
    };
    let plain = passes(|_, depth| ListEntry::Plain {
        depth,
        stencil: READ,
        mask: None,
    });
    let commands = passes(|id, depth| ListEntry::Command(Box::new(draw(id, depth, READ))));
    assert_eq!(plain, commands);
    assert_eq!(plain.len(), 4);
}

/// The root draws, blurs what is there through two passes and shows that,
/// draws on, and does the same once more.
#[test]
fn passes_that_read_a_target_so_far_run_between_its_draws() {
    let sampled = ResourceUsage::SampledRead;
    let mut scene = Scene::new();
    let root = scene.transient(color_desc());
    let [small, blurred, small_2, blurred_2] =
        std::array::from_fn(|_| scene.transient(color_desc()));
    let show =
        |id, texture| ListEntry::Command(Box::new(draw(id, None, None).reads(texture, sampled)));
    scene.target(
        ROOT,
        root,
        None,
        vec![
            ListEntry::Command(Box::new(draw(1, None, None))),
            show(2, blurred),
            ListEntry::Command(Box::new(draw(3, None, None))),
            show(4, blurred_2),
            ListEntry::Command(Box::new(draw(5, None, None))),
        ],
    );
    // Out of order, to leave the order to the scheduler.
    scene.input.generators = vec![
        color_pass(13, blurred_2, clear()).reads(small_2, sampled),
        color_pass(11, blurred, clear()).reads(small, sampled),
        color_pass(12, small_2, clear()).reads(root, sampled),
        color_pass(10, small, clear()).reads(root, sampled),
    ];
    scene.sequence(vec![
        SequenceItem::Target(ROOT),
        SequenceItem::Pass(present(20, root)),
    ]);
    let schedule = scene.schedule();

    let units: Vec<_> = schedule.plan.passes.iter().map(|pass| pass.unit).collect();
    let own = |id| Unit::Work(WorkId(id));
    assert_eq!(
        units,
        [
            Unit::Target(ROOT),
            own(10),
            own(11),
            Unit::Target(ROOT),
            own(12),
            own(13),
            Unit::Target(ROOT),
            own(20),
        ]
    );
    assert_eq!(split(&schedule, ROOT), [vec![0], vec![1, 2], vec![3, 4]]);
    // The second one reads what the first one left, and what came after it.
    assert_eq!(versions(&schedule.plan.passes[1], root), (Some(1), None));
    assert_eq!(versions(&schedule.plan.passes[4], root), (Some(2), None));
    assert_eq!(steps(&schedule).concat(), [0, 1, 2, 3, 4, 5, 6, 7]);
}
