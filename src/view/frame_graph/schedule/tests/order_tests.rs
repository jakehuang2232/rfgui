use super::*;
use crate::view::frame_graph::schedule::constraints::{Edge, EdgeKind};

fn passes(works: Vec<Work>) -> Vec<SequenceItem> {
    works.into_iter().map(SequenceItem::Pass).collect()
}

fn edge(from: usize, to: usize, resource: ResourceId, kind: EdgeKind) -> Edge {
    Edge {
        from,
        to,
        resource,
        kind,
    }
}

#[test]
fn order_is_kept_between_live_passes_only() {
    let mut scene = Scene::new();
    let shared = scene.transient(color_desc());
    let sampled = ResourceUsage::SampledRead;
    scene.sequence(passes(vec![
        color_pass(0, shared, clear()).requested(),
        compute(1).reads(shared, sampled).requested(),
        // Nothing sees this version, because the next pass replaces it.
        color_pass(2, shared, load()),
        color_pass(3, shared, clear()).requested(),
        color_pass(4, shared, load()).requested(),
    ]));
    let schedule = scene.schedule();

    assert_eq!(schedule.structure.culled, [2]);
    assert_eq!(
        schedule.structure.constraints.edges,
        [
            edge(0, 1, shared, EdgeKind::ReadAfterWrite),
            edge(0, 3, shared, EdgeKind::WriteAfterWrite),
            edge(1, 3, shared, EdgeKind::WriteAfterRead),
            edge(3, 4, shared, EdgeKind::ReadAfterWrite),
        ]
    );
    assert_eq!(schedule.plan.order, [0, 1, 3, 4]);
}

#[test]
fn a_barrier_keeps_unrelated_passes_on_their_side() {
    let order_with = |permits| {
        let mut scene = Scene::new();
        let first = scene.transient(color_desc());
        let second = scene.transient(color_desc());
        scene.sequence(passes(vec![
            color_pass(0, first, clear()).requested(),
            color_pass(1, second, clear()).requested(),
            compute(2).requested().with_permits(permits),
            color_pass(3, first, load()).requested(),
            color_pass(4, second, load()).requested(),
        ]));
        let schedule = scene.schedule();
        (
            steps(&schedule),
            schedule.structure.constraints.segments.clone(),
        )
    };

    let (barrier_steps, segments) = order_with(Permits::empty());
    assert_eq!(barrier_steps, [[0], [1], [2], [3], [4]]);
    assert_eq!(segments, vec![vec![0, 1], vec![2], vec![3, 4]]);

    // Freed from the barrier, compatible passes move together.
    let (free_steps, segments) = order_with(Permits::ORDER_BY_RESOURCES);
    assert_eq!(free_steps, vec![vec![0, 3], vec![1, 4], vec![2]]);
    assert_eq!(segments, [[0, 1, 2, 3, 4]]);
}

#[test]
fn writing_the_same_resource_orders_passes_that_read_nothing() {
    let edges_for = |same: bool| {
        let mut scene = Scene::new();
        let first = scene.buffer();
        let other = scene.buffer();
        let second = if same { first } else { other };
        let access = WriteAccess::Storage {
            keeps_contents: false,
        };
        scene.sequence(passes(vec![
            compute(0).writes(first, access).requested(),
            compute(1).writes(second, access).requested(),
        ]));
        let edges = scene.schedule().structure.constraints.edges.clone();
        (edges, first)
    };

    assert!(edges_for(false).0.is_empty());
    let (edges, shared) = edges_for(true);
    assert_eq!(edges, [edge(0, 1, shared, EdgeKind::WriteAfterWrite)]);
}

#[test]
fn the_result_does_not_depend_on_how_resources_are_listed() {
    let mut scene = Scene::new();
    let textures: Vec<_> = (0..12).map(|_| scene.transient(color_desc())).collect();
    let mut works = Vec::new();
    for (position, &texture) in textures.iter().enumerate() {
        works.push(color_pass(position as u64, texture, clear()).requested());
    }
    for (position, pair) in textures.windows(2).enumerate() {
        let id = (textures.len() + position) as u64;
        let pass = color_pass(id, pair[1], load()).reads(pair[0], ResourceUsage::SampledRead);
        works.push(pass.requested());
    }
    scene.sequence(passes(works));

    let schedule = scene.schedule();
    scene.input.resources.reverse();
    assert_eq!(scene.schedule(), schedule);
}

#[test]
fn work_grows_linearly_with_the_passes() {
    const READERS: usize = 400;
    let mut scene = Scene::new();
    let shared = scene.transient(color_desc());
    let mut works = vec![color_pass(0, shared, clear()).requested()];
    for id in 1..=READERS as u64 {
        let own = scene.persistent(color_desc());
        let pass = color_pass(id, own, load()).reads(shared, ResourceUsage::SampledRead);
        works.push(pass.requested());
    }
    works.push(color_pass(9999, shared, clear()).requested());
    scene.sequence(passes(works));
    let schedule = scene.schedule();

    // One edge into each reader, one out of it, and one between the writers.
    assert_eq!(schedule.structure.constraints.edges.len(), 2 * READERS + 1);
    // A pass enters and leaves at most two heaps.
    assert!(schedule.plan.heap_operations <= 4 * schedule.plan.order.len());
}
