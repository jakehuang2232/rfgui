use glam::Mat4;

use super::*;
use crate::view::compositor::property_tree::{
    EffectNodeId, LayoutPositionNodeId, SpatialPositionReference, TransformNodeId,
};
use crate::view::frame_graph::scene::tests::world::{Style, VIEW, World, faded, moved_by};
use crate::view::frame_graph::scene::{MaskEdge, OrderItem};
use crate::view::paint::tests::scene_tests::Random;

fn style(random: &mut Random, elements: &[NodeKey]) -> Style {
    let place = |random: &mut Random| [0, 1].map(|_| random.below(200) as f32);
    match random.below(9) {
        0 => moved_by(random.below(50) as f32, 3.0),
        1 => faded(0.5),
        2 => Style {
            transform: Some(Mat4::from_rotation_z(0.3)),
            opacity: Some(0.7),
            ..Style::default()
        },
        3 => Style {
            scroll: Some(place(random)),
            clip_contents: Some([10, 10, 150, 150]),
            ..Style::default()
        },
        4 => Style {
            clip_to_viewport: Some([20, 0, 100, 300]),
            ..faded(0.25)
        },
        5 if !elements.is_empty() => Style {
            anchor: Some((elements[random.below(elements.len())], place(random))),
            ..Style::default()
        },
        _ => Style::default(),
    }
}

/// Every run is checked against one from scratch.
#[test]
fn nodes_that_change_go_and_return_reach_what_needs_them() {
    let mut left_out = 0;
    for seed in 0..60 {
        let mut random = Random(seed);
        let mut world = World::default();
        let mut elements = Vec::new();
        let mut commands = Vec::new();
        for index in 0..30 {
            let parent = (!random.one_in(4) && index > 0).then(|| elements[random.below(index)]);
            let style = style(&mut random, &elements);
            let element = world.element(parent, style);
            elements.push(element);
            let bounds = [
                random.below(300) as f32,
                random.below(200) as f32,
                30.0,
                20.0,
            ];
            if random.one_in(8) {
                world.mask(element, MaskEdge::Push, bounds);
                commands.push(world.paint(element, "inside", bounds));
                if random.one_in(2) {
                    let freed = Style {
                        clip_to_viewport: Some([0, 0, 300, 300]),
                        ..Style::default()
                    };
                    let freed = world.element(Some(element), freed);
                    commands.push(world.paint(freed, "freed", bounds));
                    commands.push(world.paint(element, "later", bounds));
                }
                world.mask(element, MaskEdge::Pop, bounds);
            } else {
                commands.push(world.paint(element, "painted", bounds));
            }
        }
        let healthy = world.nodes.clone();
        for _ in 0..25 {
            let owner = elements[random.below(elements.len())];
            let nodes = &mut world.nodes;
            match random.below(9) {
                0 => {
                    nodes.positions.remove(&LayoutPositionNodeId(owner));
                    nodes.effects.remove(&EffectNodeId(owner));
                }
                1 => {
                    nodes.transforms.remove(&TransformNodeId(owner));
                }
                2 => *nodes = healthy.clone(),
                3 => {
                    if let Some(node) = nodes.effects.get_mut(&EffectNodeId(owner)) {
                        node.opacity = random.below(5) as f32 / 4.0;
                    }
                }
                4 => {
                    for node in nodes.scrolls.values_mut() {
                        node.offset.y += 7.0;
                    }
                }
                5 => {
                    let anchor = elements[random.below(elements.len())];
                    let node = nodes.positions.get_mut(&LayoutPositionNodeId(owner));
                    if let Some(node) = node {
                        node.reference = SpatialPositionReference::Anchor(anchor);
                    }
                }
                6 => {
                    let command = commands[random.below(commands.len())];
                    world.change(command, |traits| {
                        traits
                            .permits
                            .toggle(crate::view::frame_graph::schedule::command::Permits::CULL);
                    });
                }
                7 => {
                    let root = world.scene.root();
                    let segments: Vec<_> = world
                        .scene
                        .paint_order()
                        .filter(|item| matches!(item, OrderItem::Segment(_)))
                        .collect();
                    let item = segments[random.below(segments.len())];
                    world.scene.move_item(item, root, None).unwrap();
                }
                _ => {
                    let extra = world.paint(owner, "extra", [5.0, 5.0, 40.0, 40.0]);
                    if random.one_in(2) {
                        world.scene.remove_command(extra).unwrap();
                    }
                }
            }
            left_out += world.isolation(&VIEW).excluded.len();
        }
    }
    assert!(left_out > 100, "{left_out}");
}

/// The rest comes from the last list as it is.
#[test]
fn a_list_says_where_it_differs_from_the_last_one() {
    let mut world = World::default();
    let still = world.element(None, Style::default());
    let moving = world.element(
        None,
        Style {
            anchor: Some((still, [10.0, 10.0])),
            ..Style::default()
        },
    );
    let mut commands = Vec::new();
    for index in 0..6 {
        let owner = if index == 4 { moving } else { still };
        commands.push(world.paint(owner, "row", [0.0, index as f32 * 30.0, 90.0, 20.0]));
    }
    let first = world.targets(&VIEW).root;
    let places = |world: &mut World| {
        let list = world.targets(&VIEW).root;
        list.change.map(|change| change.places)
    };
    assert_eq!(first.len(), 6);
    assert_eq!(places(&mut world), None);
    world.change(commands[2], |_| ());
    assert_eq!(places(&mut world), Some(vec![2]));
    let position = LayoutPositionNodeId(moving);
    let position = world.nodes.positions.get_mut(&position).unwrap();
    position.translation_at_scroll_zero.x += 5.0;
    assert_eq!(places(&mut world), Some(vec![4]));
    assert_eq!(places(&mut world), None);
}
