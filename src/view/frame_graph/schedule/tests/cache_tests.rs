use super::random_scenes::{Frame, RandomScene};
use super::rewrite_tests::{cleared, redeclare, root_scene, unpremultiply};
use super::*;
use crate::view::frame_graph::schedule::cache::{ScheduleCache, ScheduleReuse};
use crate::view::frame_graph::schedule::outline::Outline;
use crate::view::frame_graph::schedule::summary::{ListSummary, OpenMasks, Run};

const SCENES: u64 = 60;
const FRAMES: usize = 60;

/// Schedules a frame, and checks that a compile from scratch agrees.
fn next_frame(cache: &mut ScheduleCache, scene: &Scene) -> (Schedule, ScheduleReuse) {
    let result = cache.schedule(&scene.input);
    assert_eq!(result, schedule(&scene.input));
    (result.expect("the input is valid"), cache.reuse)
}

/// Schedules without joining entries into runs first.
fn schedule_entry_by_entry(input: &ScheduleInput) -> Result<Schedule, ScheduleError> {
    let outline = Outline::new(input, |list| {
        let entries = list.entries.iter().enumerate();
        let runs = entries.scan(OpenMasks::default(), |masks, (position, entry)| {
            let run = Run::starting_with(position, entry, *masks);
            masks.pass(entry);
            Some(run)
        });
        Rc::new(ListSummary {
            runs: runs.collect(),
        })
    });
    ScheduleCache::default().schedule_outline(input, outline)
}

#[test]
fn reusing_the_last_frame_changes_nothing() {
    let (mut rewrites, mut same_structure, mut same_plan) = (0, 0, 0);
    for seed in 0..SCENES {
        let mut scene = RandomScene::new(seed);
        let mut cache = ScheduleCache::default();
        for frame in 0..FRAMES {
            let Frame { input, is_broken } = scene.next_frame();
            let result = cache.schedule(&input);
            let context = format!("scene {seed}, frame {frame}");
            assert_eq!(result.is_err(), is_broken, "{context}: {result:?}");
            assert_eq!(result, schedule(&input), "{context}");
            if let Ok(schedule) = result {
                rewrites += usize::from(schedule.rewrite.is_ok());
                same_structure += usize::from(cache.reuse.structure);
                same_plan += usize::from(cache.reuse.plan);
            }
        }
    }
    // The frames differ in ways that matter to each layer.
    assert!(rewrites > 0);
    assert!(0 < same_plan && same_plan < same_structure);
    assert!(same_structure < SCENES as usize * FRAMES);
}

#[test]
fn joining_entries_into_runs_changes_nothing() {
    for seed in 0..SCENES {
        let mut scene = RandomScene::new(seed);
        for frame in 0..FRAMES {
            let Frame { input, .. } = scene.next_frame();
            assert_eq!(
                schedule(&input),
                schedule_entry_by_entry(&input),
                "scene {seed}, frame {frame}"
            );
        }
    }
}

#[test]
fn content_and_size_are_updated_without_redoing_any_layer() {
    let mut scene = root_scene();
    let mut cache = ScheduleCache::default();
    let (first, _) = next_frame(&mut cache, &scene);

    let clear = TargetClear {
        color: Some([0.5, 0.6, 0.7, 1.0]),
        ..cleared(1.0)
    };
    scene.change_entries(0, |entries| {
        entries[0] = ListEntry::Clear(clear);
        if let ListEntry::Command(work) = &mut entries[1] {
            work.desc.content.0 += 1;
        }
    });
    // A window resize.
    let surface = scene.input.surface.as_mut().unwrap();
    (surface.width, surface.height) = (32, 32);
    for (position, format) in [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Depth24PlusStencil8,
    ]
    .into_iter()
    .enumerate()
    {
        let desc = TextureDesc::new(32, 32, format, wgpu::TextureDimension::D2);
        redeclare(&mut scene, position, desc);
    }

    let (second, reuse) = next_frame(&mut cache, &scene);
    assert_eq!(
        reuse,
        ScheduleReuse {
            lists_summarized: 1,
            structure: true,
            plan: true,
            ..ScheduleReuse::default()
        }
    );
    assert!(Rc::ptr_eq(&first.plan, &second.plan));
    assert_eq!(second.clear_values[0].color(0), [0.5, 0.6, 0.7, 1.0]);
}

#[test]
fn a_reader_between_two_draws_splits_a_target_whose_list_is_unchanged() {
    let mut scene = Scene::new();
    let root = scene.transient(color_desc());
    let child = scene.transient(color_desc());
    let composite = ListEntry::Composite {
        child: CHILD,
        work: Box::new(draw(1, None, None)),
    };
    let entries = vec![
        ListEntry::Command(Box::new(draw(0, None, None))),
        composite,
        ListEntry::Command(Box::new(draw(2, None, None))),
    ];
    scene.target(ROOT, root, None, entries);
    let plain = ListEntry::Command(Box::new(draw(3, None, None)));
    let reader = ListEntry::Command(Box::new(
        draw(3, None, None).reads(root, ResourceUsage::SampledRead),
    ));
    scene.target(CHILD, child, None, vec![plain.clone()]);
    scene.sequence(vec![
        SequenceItem::Target(ROOT),
        SequenceItem::Pass(present(4, root)),
    ]);
    let mut cache = ScheduleCache::default();
    let (schedule, _) = next_frame(&mut cache, &scene);
    assert_eq!(split(&schedule, ROOT), [[0, 1, 2]]);

    // Two runs of the root, one of the child, and the present.
    let recut = ScheduleReuse {
        lists_summarized: 1,
        runs_walked: 4,
        ..ScheduleReuse::default()
    };
    scene.change_entries(1, |entries| entries[0] = reader);
    let (schedule, reuse) = next_frame(&mut cache, &scene);
    assert_eq!(split(&schedule, ROOT), vec![vec![0], vec![1, 2]]);
    assert_eq!(reuse, recut);

    scene.change_entries(1, |entries| entries[0] = plain);
    let (schedule, reuse) = next_frame(&mut cache, &scene);
    assert_eq!(split(&schedule, ROOT), [[0, 1, 2]]);
    assert_eq!(reuse, recut);
}

#[test]
fn the_rewrite_is_decided_again_when_only_a_value_changes() {
    // Whether the structure is unaffected, and the change.
    let changes: [(bool, fn(&mut Scene)); 5] = [
        (true, |scene| {
            for (position, desc) in [color_desc(), depth_stencil_desc()].iter().enumerate() {
                let narrow = TextureDesc::new(40, 64, desc.format(), wgpu::TextureDimension::D2);
                redeclare(scene, position, narrow);
            }
        }),
        (true, |scene| {
            redeclare(scene, 0, color_desc().with_origin(1, 0));
        }),
        (true, |scene| {
            scene.change_entries(0, |entries| entries[0] = ListEntry::Clear(cleared(0.5)));
        }),
        (true, |scene| {
            let format = wgpu::TextureFormat::Depth32FloatStencil8;
            let desc = TextureDesc::new(64, 64, format, wgpu::TextureDimension::D2);
            redeclare(scene, 1, desc);
        }),
        (false, |scene| {
            let clear = TargetClear {
                stencil: None,
                ..cleared(1.0)
            };
            scene.change_entries(0, |entries| entries[0] = ListEntry::Clear(clear));
        }),
    ];
    let scene_with = |change: fn(&mut Scene)| {
        let mut scene = root_scene();
        unpremultiply(&mut scene);
        change(&mut scene);
        scene
    };
    let forwarded = scene_with(|_| {});
    let mut cache = ScheduleCache::default();
    let (first, _) = next_frame(&mut cache, &forwarded);
    assert!(first.rewrite.is_ok());

    for (same_structure, change) in changes {
        let (kept, reuse) = next_frame(&mut cache, &scene_with(change));
        assert!(kept.rewrite.is_err());
        assert_eq!((reuse.structure, reuse.plan), (same_structure, false));
        let (again, reuse) = next_frame(&mut cache, &forwarded);
        assert_eq!(again, first);
        assert_eq!((reuse.structure, reuse.plan), (same_structure, false));
    }
}

#[test]
fn a_changed_write_or_permit_is_a_changed_structure() {
    let scene_with = |same_buffer: bool, permits| {
        let mut scene = Scene::new();
        let first = scene.buffer();
        let other = scene.buffer();
        let second = if same_buffer { first } else { other };
        let access = WriteAccess::Storage {
            keeps_contents: false,
        };
        let works = [
            compute(0).writes(first, access).requested(),
            compute(1)
                .writes(second, access)
                .with_permits(permits)
                .requested(),
        ];
        scene.sequence(works.into_iter().map(SequenceItem::Pass).collect());
        scene
    };
    for changed in [scene_with(true, FREE), scene_with(false, Permits::MERGE)] {
        let mut cache = ScheduleCache::default();
        next_frame(&mut cache, &scene_with(false, FREE));
        let (_, reuse) = next_frame(&mut cache, &changed);
        let expected = ScheduleReuse {
            runs_walked: 2,
            ..ScheduleReuse::default()
        };
        assert_eq!(reuse, expected);
    }
}

#[test]
fn work_does_not_grow_with_what_is_unchanged_or_plain() {
    const TARGETS: usize = 300;
    const LONG_LIST: u64 = 5000;
    let mut scene = Scene::new();
    let mut last_id = 0;
    let mut plain = || {
        last_id += 1;
        ListEntry::Command(Box::new(draw(last_id, None, None).requested()))
    };
    for target in 0..TARGETS {
        let color = scene.transient(color_desc());
        let len = if target == 0 { LONG_LIST } else { 3 };
        let entries = (0..len).map(|_| plain()).collect();
        scene.target(TargetId(target as u32), color, None, entries);
    }
    let mut cache = ScheduleCache::default();
    let (schedule, reuse) = next_frame(&mut cache, &scene);
    // Every list is a single run, however long.
    let mut expected = ScheduleReuse {
        lists_summarized: TARGETS,
        runs_walked: TARGETS,
        ..ScheduleReuse::default()
    };
    assert_eq!(reuse, expected);
    assert_eq!(schedule.plan.order.len(), TARGETS);
    assert!(schedule.plan.heap_operations <= 4 * TARGETS);

    scene.change_entries(7, |entries| entries.push(plain()));
    let (_, reuse) = next_frame(&mut cache, &scene);
    expected.lists_summarized = 1;
    assert_eq!(reuse, expected);
}
