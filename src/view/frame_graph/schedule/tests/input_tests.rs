use super::*;

#[test]
fn shared_inputs_are_declared_once_before_their_first_reader() {
    let mut scene = Scene::new();
    let mask = scene.transient(color_desc());
    let layer = scene.transient(color_desc());
    let sampled = ResourceUsage::SampledRead;
    let composite = |id| ListEntry::Composite {
        child: CHILD,
        work: Box::new(draw(id, None, None)),
    };
    scene.target(
        ROOT,
        ResourceId::SurfaceColor,
        None,
        vec![
            ListEntry::Command(Box::new(draw(1, None, None))),
            composite(2),
            ListEntry::Command(Box::new(draw(3, None, None).reads(mask, sampled))),
            composite(4),
        ],
    );
    scene.target(
        CHILD,
        layer,
        None,
        vec![ListEntry::Command(Box::new(
            draw(5, None, None).reads(mask, sampled),
        ))],
    );
    scene.input.generators = vec![color_pass(6, mask, clear())];
    scene.sequence(vec![SequenceItem::Target(ROOT)]);
    let schedule = scene.schedule();

    let units: Vec<_> = schedule.plan.passes.iter().map(|pass| pass.unit).collect();
    assert_eq!(
        units,
        [
            Unit::Work(WorkId(6)),
            Unit::Target(CHILD),
            Unit::Target(ROOT),
        ]
    );
    // Neither the child nor the generator needs the root's drawing so far, so
    // the root stays one pass.
    assert_eq!(split(&schedule, ROOT), [[0, 1, 2, 3]]);
}

#[test]
fn requested_work_nothing_reaches_still_runs() {
    let mut scene = Scene::new();
    let first = scene.transient(color_desc());
    let second = scene.transient(color_desc());
    scene.input.generators = vec![
        color_pass(1, first, clear()),
        color_pass(2, second, clear()).requested(),
    ];
    let schedule = scene.schedule();

    assert_eq!(schedule.plan.order, [pass_of(&schedule, 2)]);
    assert_eq!(schedule.structure.culled, [pass_of(&schedule, 1)]);
}

#[test]
fn permits_that_need_bounds_are_dropped_and_reported_without_them() {
    let mut scene = Scene::new();
    let permits = FREE | Permits::CULL | Permits::REORDER;
    let mut bounded = draw(2, None, None).with_permits(permits);
    bounded.desc.bounds = Some(crate::ui::Rect::new(0.0, 0.0, 1.0, 1.0));
    scene.target(
        ROOT,
        ResourceId::SurfaceColor,
        None,
        vec![
            ListEntry::Command(Box::new(draw(1, None, None).with_permits(permits))),
            ListEntry::Command(Box::new(bounded)),
        ],
    );
    scene.sequence(vec![SequenceItem::Target(ROOT)]);
    let schedule = scene.schedule();

    let [dropped] = schedule.structure.dropped_permits.as_slice() else {
        panic!("one command drops permits");
    };
    assert_eq!(dropped.work, WorkId(1));
    assert_eq!(dropped.permits, Permits::CULL | Permits::REORDER);
}

#[test]
fn attachments_that_do_not_fit_together_only_spoil_their_own_pass() {
    let mismatch_with = |desc: TextureDesc| {
        let mut scene = Scene::new();
        let color = scene.transient(color_desc().with_size(5, 5));
        let other = scene.transient(desc);
        let pass = color_pass(1, color, clear()).writes(other, WriteAccess::Color(clear()));
        scene.sequence(vec![SequenceItem::Pass(pass.requested())]);
        let schedule = scene.schedule();
        assert_eq!(schedule.plan.order, [0]);
        schedule.mismatches.get(&0).copied()
    };
    let other = ResourceId::Declared(1);

    assert_eq!(
        mismatch_with(color_desc().with_size(9, 9)),
        Some(AttachmentMismatch::Extent(other))
    );
    assert_eq!(
        mismatch_with(color_desc().with_size(5, 5).with_sample_count(4)),
        Some(AttachmentMismatch::SampleCount(other))
    );
    // Both are allocated with eight texels a side.
    assert_eq!(mismatch_with(color_desc().with_size(7, 7)), None);
}

#[test]
fn contradictory_inputs_are_errors() {
    let error_of = |build: fn(&mut Scene)| {
        let mut scene = Scene::new();
        build(&mut scene);
        schedule(&scene.input).err()
    };
    let sampled = ResourceUsage::SampledRead;

    let missing_writer = error_of(|scene| {
        let empty = scene.transient(color_desc());
        let reader = compute(1).reads(empty, ResourceUsage::SampledRead);
        scene.sequence(vec![SequenceItem::Pass(reader.requested())]);
    });
    assert_eq!(
        missing_writer,
        Some(ScheduleError::MissingWriter {
            reader: Unit::Work(WorkId(1)),
            resource: ResourceId::Declared(0),
        })
    );

    let unread_reader = error_of(|scene| {
        let empty = scene.transient(color_desc());
        let reader = compute(1).reads(empty, ResourceUsage::SampledRead);
        scene.sequence(vec![SequenceItem::Pass(reader)]);
    });
    assert_eq!(unread_reader, None, "culled work reads nothing");

    let feedback = error_of(|scene| {
        let color = scene.transient(color_desc());
        let pass = color_pass(1, color, load()).reads(color, ResourceUsage::SampledRead);
        scene.sequence(vec![SequenceItem::Pass(pass)]);
    });
    assert_eq!(
        feedback,
        Some(ScheduleError::ConflictingUsage {
            unit: Unit::Work(WorkId(1)),
            resource: ResourceId::Declared(0),
        })
    );

    let sampled_buffer = error_of(|scene| {
        let buffer = scene.buffer();
        let reader = compute(1).reads(buffer, ResourceUsage::SampledRead);
        scene.sequence(vec![SequenceItem::Pass(reader)]);
    });
    assert_eq!(
        sampled_buffer,
        Some(ScheduleError::UsageMismatch {
            resource: ResourceId::Declared(0),
            usage: sampled,
        })
    );

    let mixed_sample_counts = error_of(|scene| {
        let color = scene.transient(color_desc());
        let depth = scene.transient(depth_stencil_desc().with_sample_count(4));
        scene.target(ROOT, color, Some(depth), Vec::new());
    });
    assert_eq!(
        mixed_sample_counts,
        Some(ScheduleError::MismatchedTarget(
            ROOT,
            AttachmentMismatch::SampleCount(ResourceId::Declared(1))
        ))
    );

    let composited_into_itself = error_of(|scene| {
        for (id, child) in [(ROOT, CHILD), (CHILD, ROOT)] {
            let color = scene.transient(color_desc());
            let work = draw(1, None, None);
            scene.target(
                id,
                color,
                None,
                vec![ListEntry::Composite {
                    child,
                    work: Box::new(work),
                }],
            );
        }
        scene.sequence(vec![SequenceItem::Target(ROOT)]);
    });
    assert_eq!(
        composited_into_itself,
        Some(ScheduleError::TargetCycle(ROOT))
    );
}
