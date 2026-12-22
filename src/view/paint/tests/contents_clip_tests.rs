use super::*;

#[test]
fn contents_clip_intersects_ancestor_replace_and_explicit_empty_culls() {
    let mut artifact = image_artifact();
    let contents = add_inherited_contents_clip(&mut artifact, [20, 30, 80, 80]);
    let outer_owner = unique_synthetic_owner(&artifact);
    artifact
        .owner_nodes
        .iter_mut()
        .find(|snapshot| snapshot.owner == contents.owner)
        .expect("contents owner")
        .parent = Some(outer_owner);
    artifact.owner_nodes.push(PaintOwnerSnapshot {
        owner: outer_owner,
        parent: None,
        snap: crate::view::paint::PaintOwnerSnap::INHERIT,
        child_clip: None,
    });
    let outer = ClipNodeId {
        owner: outer_owner,
        role: ClipNodeRole::SelfClip,
    };
    artifact
        .clip_nodes
        .iter_mut()
        .find(|snapshot| snapshot.id == contents)
        .expect("contents clip")
        .parent = Some(outer);
    artifact.clip_nodes.push(ClipNodeSnapshot {
        id: outer,
        owner: outer_owner,
        parent: None,
        geometry: crate::view::compositor::property_tree::ClipGeometry::Viewport([0, 0, 50, 60]),
        behavior: ClipBehavior::Replace,
        mask_scope: None,
        generation: 1,
    });

    let draws = root_draws(&artifact, None);
    assert_eq!(draws.len(), 1);
    assert_eq!(draws[0].1.scissor, Some([20, 30, 30, 30]));

    let mut empty = artifact;
    empty
        .clip_nodes
        .iter_mut()
        .find(|snapshot| snapshot.id == contents)
        .expect("contents clip")
        .geometry = crate::view::compositor::property_tree::ClipGeometry::Viewport([20, 30, 0, 0]);
    assert_eq!(root_draws(&empty, None), []);
}

#[test]
fn nested_self_replace_escapes_ancestor_contents_intersection() {
    let mut artifact = image_artifact();
    let leaf = artifact.chunks[0].owner;
    let outer_owner = unique_synthetic_owner(&artifact);
    artifact
        .owner_nodes
        .iter_mut()
        .find(|snapshot| snapshot.owner == leaf)
        .unwrap()
        .parent = Some(outer_owner);
    artifact.owner_nodes.push(PaintOwnerSnapshot {
        owner: outer_owner,
        parent: None,
        snap: crate::view::paint::PaintOwnerSnap::INHERIT,
        child_clip: None,
    });
    let contents = ClipNodeId {
        owner: outer_owner,
        role: ClipNodeRole::ContentsClip,
    };
    let own = ClipNodeId {
        owner: leaf,
        role: ClipNodeRole::SelfClip,
    };
    artifact.clip_nodes.extend([
        ClipNodeSnapshot {
            id: contents,
            owner: outer_owner,
            parent: None,
            geometry: crate::view::compositor::property_tree::ClipGeometry::Viewport([
                20, 30, 10, 10,
            ]),
            behavior: ClipBehavior::Intersect,
            mask_scope: None,
            generation: 1,
        },
        ClipNodeSnapshot {
            id: own,
            owner: leaf,
            parent: Some(contents),
            geometry: crate::view::compositor::property_tree::ClipGeometry::Viewport([
                5, 6, 80, 70,
            ]),
            behavior: ClipBehavior::Replace,
            mask_scope: None,
            generation: 1,
        },
    ]);
    artifact.chunks[0].properties.clip = Some(own);

    let draws = root_draws(&artifact, None);
    assert_eq!(draws.len(), 1);
    assert_eq!(draws[0].1.scissor, Some([5, 6, 80, 70]));
}

#[test]
fn an_empty_clip_hides_only_what_it_clips() {
    let (arena, roots) = anchor_parent_self_clip_roots(1.0, false);
    let (properties, generations) = sync_identity(&arena, &roots);
    let mut artifact = whole_frame_artifact(&arena, &roots, &properties, &generations);
    assert_eq!(artifact.clip_nodes.len(), 1);
    assert!(artifact.chunks[1].properties.clip.is_none());
    artifact.clip_nodes[0].geometry = artifact.clip_nodes[0].geometry.emptied_for_test();

    let draws = root_draws(&artifact, None);
    assert_eq!(draws.len(), 1);
    assert_eq!(
        draws[0].0, artifact.ops[artifact.chunks[1].op_range.start],
        "only the unclipped sibling shows"
    );
}
