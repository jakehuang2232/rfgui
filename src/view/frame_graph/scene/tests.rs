use super::*;

pub(super) mod world;

fn command(params: u32) -> Command<u32> {
    Command {
        traits: CommandTraits {
            bounds: None,
            permits: Permits::empty(),
            absorbs: EffectSet::empty(),
            retargetable: true,
            draws_gpu_source: false,
            exceeds_srgb: false,
            backdrop_of: None,
        },
        content: ContentVersion::default(),
        params,
    }
}

/// The parameters of every command, in paint order.
fn painted(scene: &Scene<u32>) -> Vec<u32> {
    let commands = scene.paint_order().filter_map(|item| match item {
        OrderItem::Command(id) => Some(scene.command(id).unwrap().params),
        OrderItem::Segment(_) => None,
    });
    commands.collect()
}

/// The root holds `1, outer, 6`, `outer` holds `2, inner, 5`, and `inner`
/// holds `3, 4`.
struct Nested {
    scene: Scene<u32>,
    outer: SegmentId,
    inner: SegmentId,
    commands: [CommandId; 6],
}

fn nested() -> Nested {
    let mut scene = Scene::default();
    let root = scene.root();
    let mut commands = [CommandId::default(); 6];
    // Backwards, each one first in its segment.
    commands[5] = scene.insert_command(root, None, command(6)).unwrap();
    let outer = scene
        .insert_segment(root, None, GroupRefs::default())
        .unwrap();
    commands[0] = scene.insert_command(root, None, command(1)).unwrap();
    commands[4] = scene.insert_command(outer, None, command(5)).unwrap();
    let inner = scene
        .insert_segment(outer, None, GroupRefs::default())
        .unwrap();
    commands[1] = scene.insert_command(outer, None, command(2)).unwrap();
    commands[2] = scene.insert_command(inner, None, command(3)).unwrap();
    let after = Some(OrderItem::Command(commands[2]));
    commands[3] = scene.insert_command(inner, after, command(4)).unwrap();
    Nested {
        scene,
        outer,
        inner,
        commands,
    }
}

#[test]
fn paint_order_follows_inserts_moves_and_removals() {
    let Nested {
        mut scene,
        outer,
        inner,
        commands,
    } = nested();
    let root = scene.root();
    assert_eq!(painted(&scene), [1, 2, 3, 4, 5, 6]);

    // To the end of the parent's segment, the end of its own, and the front.
    let last = OrderItem::Command(commands[5]);
    scene
        .move_item(OrderItem::Segment(inner), root, Some(last))
        .unwrap();
    assert_eq!(painted(&scene), [1, 2, 5, 6, 3, 4]);
    let three = OrderItem::Command(commands[2]);
    let four = OrderItem::Command(commands[3]);
    scene.move_item(three, inner, Some(four)).unwrap();
    assert_eq!(painted(&scene), [1, 2, 5, 6, 4, 3]);
    scene.move_item(three, root, None).unwrap();
    assert_eq!(painted(&scene), [3, 1, 2, 5, 6, 4]);

    scene.remove_command(commands[0]).unwrap();
    scene.remove_segment(outer).unwrap();
    assert_eq!(painted(&scene), [3, 6, 4]);
    assert!(scene.command(commands[1]).is_none());
}

#[test]
fn a_removed_id_does_not_reach_what_took_its_slot() {
    let Nested {
        mut scene,
        inner,
        commands,
        ..
    } = nested();
    scene.remove_command(commands[2]).unwrap();
    let after = Some(OrderItem::Command(commands[3]));
    let taken = scene.insert_command(inner, after, command(7)).unwrap();
    assert_eq!(
        commands[2].0.as_ffi() as u32,
        taken.0.as_ffi() as u32,
        "the slot is used again"
    );

    let stale = SceneError::StaleCommand(commands[2]);
    assert_eq!(scene.update_content(commands[2], command(8)), Err(stale));
    assert_eq!(scene.remove_command(commands[2]), Err(stale));
    let item = OrderItem::Command(commands[2]);
    assert_eq!(scene.move_item(item, inner, None), Err(stale));
    assert_eq!(
        scene.insert_command(inner, Some(item), command(8)),
        Err(stale)
    );

    scene.remove_segment(inner).unwrap();
    let stale = SceneError::StaleSegment(inner);
    assert_eq!(scene.regroup(inner, GroupRefs::default()), Err(stale));
    assert_eq!(scene.insert_command(inner, None, command(8)), Err(stale));
    assert_eq!(painted(&scene), [1, 2, 5, 6]);
}

#[test]
fn a_refused_change_does_not_stop_the_next_one() {
    let Nested {
        mut scene,
        outer,
        inner,
        commands,
    } = nested();
    let root = scene.root();
    scene.take_deltas();
    let item = OrderItem::Segment(outer);
    for parent in [outer, inner] {
        assert_eq!(
            scene.move_item(item, parent, None),
            Err(SceneError::IntoItself(outer))
        );
    }
    assert_eq!(
        scene.move_item(item, root, Some(item)),
        Err(SceneError::AfterItself(item))
    );
    let elsewhere = OrderItem::Command(commands[2]);
    assert_eq!(
        scene.move_item(item, root, Some(elsewhere)),
        Err(SceneError::NotInSegment {
            item: elsewhere,
            segment: root
        })
    );
    assert_eq!(scene.remove_segment(root), Err(SceneError::RootSegment));
    assert_eq!(painted(&scene), [1, 2, 3, 4, 5, 6]);

    scene.move_item(item, root, None).unwrap();
    assert_eq!(painted(&scene), [2, 3, 4, 5, 1, 6]);
    assert_eq!(
        scene.take_deltas(),
        [SceneDelta::Move {
            item,
            parent: root,
            after: None
        }]
    );
}

/// The counts that let a scene without them skip the walk follow every way
/// a command comes, changes and goes.
#[test]
fn special_commands_are_known_however_they_come_and_go() {
    let drawing = |params| {
        let mut command = command(params);
        command.traits.draws_gpu_source = true;
        command.traits.exceeds_srgb = true;
        command
    };
    let found = |scene: &Scene<u32>| -> Vec<u32> {
        let commands = scene.gpu_source_commands();
        commands.map(|command| command.params).collect()
    };
    let mut scene = Scene::default();
    let root = scene.root();
    let first = scene.insert_command(root, None, drawing(1)).unwrap();
    let groups = GroupRefs::default();
    let after = Some(OrderItem::Command(first));
    let segment = scene.insert_segment(root, after, groups).unwrap();
    let second = scene.insert_command(segment, None, command(2)).unwrap();
    assert_eq!(found(&scene), [1]);
    scene.update_content(second, drawing(3)).unwrap();
    assert_eq!(found(&scene), [1, 3]);
    scene.update_content(first, command(4)).unwrap();
    assert_eq!(found(&scene), [3]);
    assert!(scene.exceeds_srgb());
    scene.remove_segment(segment).unwrap();
    assert_eq!(scene.gpu_source_draws, 0);
    assert!(!scene.exceeds_srgb());
}
