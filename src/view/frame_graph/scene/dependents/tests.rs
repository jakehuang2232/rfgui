use super::*;
use crate::view::frame_graph::scene::OrderItem;
use crate::view::frame_graph::scene::tests::world::{Style, World, moved_by};

fn anchored_to(owner: NodeKey) -> Style {
    Style {
        anchor: Some((owner, [1.0, 1.0])),
        ..Style::default()
    }
}

fn segments(world: &World, owners: &[NodeKey]) -> FxHashSet<SegmentId> {
    let scene = &world.scene;
    let segments = scene.paint_order().filter_map(|item| match item {
        OrderItem::Segment(id) => Some(id),
        OrderItem::Command(_) => None,
    });
    let is_of = |id: &SegmentId| owners.contains(&scene.groups(*id).unwrap().snap.unwrap().0);
    segments.filter(is_of).collect()
}

#[test]
fn a_change_reaches_what_is_inside_or_anchored_and_nothing_else() {
    let mut world = World::default();
    let outer = world.element(None, moved_by(1.0, 1.0));
    let inner = world.element(Some(outer), Style::default());
    let apart = world.element(None, anchored_to(inner));
    let follows = world.element(None, anchored_to(apart));
    for owner in [outer, inner, apart, follows] {
        world.segment(owner);
    }
    let mut dependents = Dependents::default();
    let mut reach = |world: &mut World, written: Option<&[NodeKey]>| {
        let written = written.map(|owners| owners.iter().copied().collect());
        let deltas = world.scene.take_deltas();
        dependents.update(&world.scene, &deltas, &world.nodes, written.as_ref())
    };
    assert_eq!(reach(&mut world, None), Reach::Everything);
    // Nothing is known of it yet, so whatever may have changed counts.
    let inside = segments(&world, &[apart, follows]);
    assert_eq!(reach(&mut world, Some(&[apart])), Reach::Segments(inside));
    // Written, but the same.
    assert!(reach(&mut world, Some(&[outer, apart])).is_nothing());

    let move_by = |world: &mut World, owner| {
        let position = world.nodes.positions.get_mut(&LayoutPositionNodeId(owner));
        position.unwrap().translation_at_scroll_zero.x += 1.0;
    };
    move_by(&mut world, apart);
    let inside = segments(&world, &[apart, follows]);
    assert_eq!(reach(&mut world, Some(&[apart])), Reach::Segments(inside));

    // Without the anchor the ways through it are gone, and come back with it.
    let position = LayoutPositionNodeId(apart);
    let node = world.nodes.positions.remove(&position).unwrap();
    reach(&mut world, Some(&[apart]));
    move_by(&mut world, inner);
    let inside = segments(&world, &[inner]);
    assert_eq!(reach(&mut world, Some(&[inner])), Reach::Segments(inside));
    world.nodes.positions.insert(position, node);
    let inside = segments(&world, &[apart, follows]);
    assert_eq!(reach(&mut world, Some(&[apart])), Reach::Segments(inside));
    move_by(&mut world, inner);
    let inside = segments(&world, &[inner, apart, follows]);
    assert_eq!(reach(&mut world, Some(&[inner])), Reach::Segments(inside));
}

#[test]
fn owners_leave_with_the_last_segment_that_needs_them() {
    let mut world = World::default();
    let outer = world.element(None, Style::default());
    let inner = world.element(Some(outer), anchored_to(outer));
    let segment = world.segment(inner);
    let mut dependents = Dependents::default();
    let none = FxHashSet::default();
    let mut update = |world: &mut World| {
        let deltas = world.scene.take_deltas();
        dependents.update(&world.scene, &deltas, &world.nodes, Some(&none));
        dependents.owners.len()
    };
    assert_eq!(update(&mut world), 2);
    world.scene.remove_segment(segment).unwrap();
    assert_eq!(update(&mut world), 0);
}
