//! Which chunks there are, and in what order.

use super::*;

fn order(arena: &NodeArena, roots: &[NodeKey]) -> Vec<(NodeKey, PaintNodePhase, u16)> {
    let (properties, generations) = synced(arena, roots);
    let frame = record_surface_dag_frame_artifact(arena, roots, &properties, &generations);
    let chunks = frame.chunks.iter();
    chunks
        .map(|chunk| (chunk.owner, chunk.id.phase, chunk.id.slot))
        .collect()
}

use PaintNodePhase::{AfterChildren, BeforeChildren};

#[test]
fn the_chunks_of_a_node_are_around_its_children() {
    let mut arena = NodeArena::new();
    let root = insert(&mut arena, None, PlanHost::new(0x8f00, &[0, 1], &[0, 1]));
    let child = insert(&mut arena, Some(root), PlanHost::new(0x8f01, &[0], &[]));
    assert_eq!(
        order(&arena, &[root]),
        [
            (root, BeforeChildren, 0),
            (root, BeforeChildren, 1),
            (child, BeforeChildren, 0),
            (root, AfterChildren, 0),
            (root, AfterChildren, 1),
        ]
    );
}

#[test]
fn a_node_that_draws_nothing_still_has_children() {
    let mut arena = NodeArena::new();
    let parent = insert(&mut arena, None, PlanHost::transparent(0x8f10));
    let child = insert(&mut arena, Some(parent), PlanHost::new(0x8f11, &[0], &[]));
    let leaf = insert(&mut arena, None, PlanHost::transparent(0x8f12));
    assert_eq!(order(&arena, &[parent, leaf]), [(child, BeforeChildren, 0)]);
}

#[test]
fn contents_paint_in_the_properties_of_the_children() {
    let mut arena = NodeArena::new();
    let mut host = PlanHost::new(0x8f18, &[0], &[]);
    host.scope = PaintPropertyScope::Contents;
    host.contents_scissor = Some([3, 4, 20, 10]);
    let root = insert(&mut arena, None, host);
    let (properties, generations) = synced(&arena, &[root]);
    let states = properties.node_state_for(root).expect("property states");
    assert_eq!(states.paint.clip, None);

    let frame = record_surface_dag_frame_artifact(&arena, &[root], &properties, &generations);
    assert_eq!(frame.chunks[0].properties, states.descendants);
    let [clip] = frame.clip_nodes.as_slice() else {
        panic!("only the contents are clipped: {:?}", frame.clip_nodes);
    };
    assert_eq!(Some(clip.id), states.descendants.clip);
    assert_eq!(clip.behavior, ClipBehavior::Intersect);
    assert_eq!(clip.geometry, ClipGeometry::Viewport([3, 4, 20, 10]));
}

#[test]
fn late_nodes_paint_after_all_others() {
    let mut arena = NodeArena::new();
    let root = insert(&mut arena, None, PlanHost::new(0x8f40, &[0], &[0]));
    let late = PlanHost::new(0x8f41, &[0], &[0]);
    let is_late = late.is_late.clone();
    let late = insert(&mut arena, Some(root), late);
    let inner = PlanHost::new(0x8f43, &[0], &[]);
    inner.is_late.set(true);
    let inner = insert(&mut arena, Some(late), inner);
    let other = insert(&mut arena, None, PlanHost::new(0x8f42, &[0], &[]));
    let roots = [root, other];
    let (properties, generations) = synced(&arena, &roots);
    let mut recorder = SceneRecorder::default();
    // The arena does not see such a host change.
    for is_now_late in [true, false, true] {
        is_late.set(is_now_late);
        let frame = record_surface_dag_frame_artifact_cached(
            &arena,
            &roots,
            &properties,
            &generations,
            &mut recorder,
        );
        let owners: Vec<_> = frame.chunks.iter().map(|chunk| chunk.owner).collect();
        let expected = if is_now_late {
            [root, root, other, late, late, inner]
        } else {
            [root, late, late, root, other, inner]
        };
        assert_eq!(owners, expected);
    }
}
