use super::*;

#[test]
fn viewport_deferred_collection_uses_trait_and_preserves_nested_dfs_order() {
    let mut arena = NodeArena::new();
    let root = arena.insert(Node::new(Box::new(RecordingElement::new(1, "root"))));
    let first = arena.insert(Node::new(Box::new(
        RecordingElement::new(2, "first").deferred(),
    )));
    let nested_normal = arena.insert(Node::new(Box::new(RecordingElement::new(
        3,
        "nested-normal",
    ))));
    let nested_deferred = arena.insert(Node::new(Box::new(
        RecordingElement::new(4, "nested-deferred").deferred(),
    )));
    let second = arena.insert(Node::new(Box::new(
        RecordingElement::new(5, "second").deferred(),
    )));
    arena.push_root(root);
    link_child(&mut arena, root, first);
    link_child(&mut arena, first, nested_normal);
    link_child(&mut arena, first, nested_deferred);
    link_child(&mut arena, root, second);

    assert_eq!(
        arena
            .collect_viewport_clip_nodes()
            .into_iter()
            .map(|node| (node.key, node.stable_id))
            .collect::<Vec<_>>(),
        vec![(first, 2), (nested_deferred, 4), (second, 5)]
    );
}

/// Subtrees observed to hold no deferred node are skipped, and only while
/// that observation holds.
#[test]
fn viewport_deferred_collection_finds_a_node_deferred_after_the_last_observation() {
    let mut arena = NodeArena::new();
    let [root, middle, leaf, other] =
        [(); 4].map(|()| arena.insert(Node::new(Box::new(clean_element()))));
    arena.push_root(root);
    link_child(&mut arena, root, middle);
    link_child(&mut arena, middle, leaf);
    link_child(&mut arena, root, other);
    let collected = |arena: &NodeArena| {
        let nodes = arena.collect_viewport_clip_nodes().into_iter();
        nodes.map(|node| node.key).collect::<Vec<_>>()
    };
    arena.refresh_subtree_dirty_cache(root);
    assert_eq!(collected(&arena), []);

    let mut style = crate::style::Style::new();
    style.insert(
        crate::style::PropertyId::Position,
        crate::style::ParsedValue::position(
            crate::style::Position::absolute().clip(crate::style::ClipMode::Viewport),
        ),
    );
    arena.with_element_taken(leaf, |element, _| {
        let element = element.as_any_mut().downcast_mut::<Element>().unwrap();
        element.apply_style(style);
    });
    assert_eq!(collected(&arena), [leaf]);
    arena.refresh_subtree_dirty_cache(root);
    assert_eq!(collected(&arena), [leaf]);
}
