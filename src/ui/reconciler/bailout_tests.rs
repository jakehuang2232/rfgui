use super::*;
use crate::ui::{RsxFragmentNode, RsxNodeIdentity};

fn element_with_children(children: Vec<RsxNode>) -> RsxNode {
    RsxNode::Fragment(Rc::new(RsxFragmentNode {
        identity: RsxNodeIdentity::new("Fragment", None),
        children,
    }))
}

#[test]
fn ptr_eq_node_is_skipped_without_patches() {
    let shared = RsxNode::text("hello");
    let old = element_with_children(vec![shared.clone(), RsxNode::text("b")]);
    // Reuse the exact same Rc for the first child; change the second.
    let new = element_with_children(vec![shared, RsxNode::text("B")]);

    let patches = reconcile(Some(&old), &new);
    // Only the second child should produce a patch; the first is bailed
    // out by the `Rc::ptr_eq` fast path in `reconcile_node`.
    assert_eq!(patches.len(), 1);
    assert!(matches!(patches[0], Patch::SetText { .. }));
}

#[test]
fn ptr_eq_whole_tree_yields_no_patches() {
    let tree = element_with_children(vec![RsxNode::text("a"), RsxNode::text("b")]);
    let patches = reconcile(Some(&tree), &tree.clone());
    assert!(patches.is_empty(), "got patches: {patches:?}");
}
