use crate::ui::{NodeRef, Provider, RsxNode, render_root, rsx};
use crate::view::{Element as Host, NodeKey, Viewport};

fn commit(view: &mut Viewport, tree: RsxNode) {
    let tree = view.with_ui_runtime(|| render_root(|| tree));
    view.render_rsx(&tree).unwrap();
}

/// Commits `tree(false)`, then `tree(true)`, and returns the nodes that
/// `refs` name before and after.
fn update(
    refs: &[NodeRef],
    tree: impl Fn(bool) -> RsxNode,
) -> (Viewport, Vec<NodeKey>, Vec<NodeKey>) {
    let mut view = Viewport::without_frames_for_test();
    view.set_size(240, 200);
    let mut keys = [false, true].map(|changed| {
        commit(&mut view, tree(changed));
        let resolve = |node| view.node_arena().resolve_node_ref(node).unwrap();
        refs.iter().map(resolve).collect::<Vec<_>>()
    });
    let after = std::mem::take(&mut keys[1]);
    (view, std::mem::take(&mut keys[0]), after)
}

#[test]
fn a_change_inside_a_fragment_root_reaches_its_own_element() {
    for elements in [1, 2] {
        let refs: [NodeRef; 3] = std::array::from_fn(|_| NodeRef::new());
        let (view, before, after) = update(&refs, |changed| {
            let inner = (elements == 2).then(|| rsx! { <Host/> });
            let own = rsx! {
                <Host node_ref={refs[0].clone()} disabled={changed}>
                    <Host node_ref={refs[1].clone()}>
                        {changed.then(|| rsx! { <Host/> })}
                    </Host>
                </Host>
            };
            let inner = RsxNode::fragment(inner.into_iter().chain([own]).collect());
            RsxNode::fragment(vec![inner, rsx! { <Host node_ref={refs[2].clone()}/> }])
        });
        assert_eq!(before, after, "{elements}");
        let arena = view.node_arena();
        assert!(!arena.interactive(after[0]), "{elements}");
        assert_eq!(arena.children_of(after[0]), [after[1]]);
        assert_eq!(arena.children_of(after[1]).len(), 1, "{elements}");
        assert!(arena.interactive(after[2]), "{elements}");
    }
}

#[test]
fn an_element_of_a_fragment_root_is_replaced_alone() {
    let refs = [NodeRef::new(), NodeRef::new()];
    let (view, before, after) = update(&refs, |changed| {
        let own = match changed {
            true => RsxNode::fragment(vec![rsx! { <Host/> }, rsx! { <Host/> }]),
            false => rsx! { <Host/> },
        };
        let own = own.with_identity(crate::ui::RsxNodeIdentity::new("Page", None));
        let first = rsx! { <Host node_ref={refs[0].clone()}/> };
        let inner = RsxNode::fragment(vec![first, own]);
        RsxNode::fragment(vec![inner, rsx! { <Host node_ref={refs[1].clone()}/> }])
    });
    assert_eq!(before, after);
    let roots = view.node_arena().roots();
    assert_eq!(roots.len(), 4);
    assert_eq!([roots[0], roots[3]], after[..]);
}

#[test]
fn a_provider_keeps_its_children_when_their_number_changes() {
    let refs = [NodeRef::new()];
    for nested in [false, true] {
        let (_, before, after) = update(&refs, |changed| {
            let content = rsx! {
                <Provider::<u8> value={1}>
                    <Host node_ref={refs[0].clone()}/>
                    {changed.then(|| rsx! { <Host/> })}
                </Provider>
            };
            match nested {
                true => rsx! { <Host><Provider::<u16> value={1}>{content}</Provider></Host> },
                false => rsx! { <Host>{content}</Host> },
            }
        });
        assert_eq!(before, after, "nested {nested}");
    }
}
