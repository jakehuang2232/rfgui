use super::{Viewport, ViewportControl};
use crate::ui::{
    NodeRef, Provider, RsxNode, Scope, component, reconcile_multi, render_root, rsx, use_context,
};
use crate::view::{Element as Host, NodeKey};
use std::cell::RefCell;
use std::rc::Rc;

fn commit(view: &mut Viewport, tree: RsxNode) {
    view.set_size(240, 200);
    let tree = view.with_ui_runtime(|| render_root(|| tree));
    view.render_rsx(&tree).unwrap();
    view.run_layout_pass();
}

fn node(view: &Viewport, node: &NodeRef) -> NodeKey {
    view.node_arena().resolve_node_ref(node).unwrap()
}

#[test]
fn the_nearest_value_of_each_type_is_found() {
    let refs: [NodeRef; 4] = std::array::from_fn(|_| NodeRef::new());
    let mut view = Viewport::new();
    commit(
        &mut view,
        rsx! {
            <Host>
                <Scope::<u8> value={1}>
                    <Scope::<u8> value={2}>
                        <Scope::<char> value={'a'}><Host node_ref={refs[0].clone()}/></Scope>
                        <Host node_ref={refs[1].clone()}/>
                    </Scope>
                    <Host><Scope::<char> value={'b'}><Host node_ref={refs[2].clone()}/></Scope></Host>
                </Scope>
                <Host node_ref={refs[3].clone()}/>
            </Host>
        },
    );
    let keys = refs.map(|r| node(&view, &r));
    let control = ViewportControl::new(&mut view);
    let found = keys.map(|key| (control.scope::<u8>(key), control.scope::<char>(key)));
    assert_eq!(
        found,
        [
            (Some(2), Some('a')),
            (Some(2), None),
            (Some(1), Some('b')),
            (None, None),
        ]
    );
    // A scope is not a node of its own.
    let root = view.node_arena().parent_of(keys[3]);
    assert_eq!(view.node_arena().parent_of(keys[0]), root);
}

#[test]
fn a_new_value_reaches_the_committed_element() {
    let target = NodeRef::new();
    let tree = |value: &str| {
        let target = rsx! { <Host node_ref={target.clone()}/> };
        rsx! { <Scope::<String> value={value.to_string()}>{target}</Scope> }
    };
    let mut view = Viewport::new();
    commit(&mut view, tree("first"));
    let key = node(&view, &target);
    let scope = |view: &mut Viewport| ViewportControl::new(view).scope::<String>(key);
    commit(&mut view, tree("second"));
    assert_eq!(scope(&mut view).as_deref(), Some("second"));
    assert_eq!(node(&view, &target), key);
}

#[component]
fn Reader(seen: &Rc<RefCell<Vec<Option<u8>>>>) -> RsxNode {
    seen.borrow_mut().push(use_context::<u8>());
    rsx! { <Host/> }
}

#[test]
fn components_do_not_see_a_scope() {
    let seen = Rc::default();
    let mut view = Viewport::new();
    commit(
        &mut view,
        rsx! {
            <Provider::<u8> value={1}>
                <Scope::<u8> value={2}><Reader seen={Rc::clone(&seen)}/></Scope>
            </Provider>
        },
    );
    assert_eq!(*seen.borrow(), [Some(1)]);
}

#[test]
fn an_equal_value_changes_nothing() {
    let tree = || render_root(|| rsx! { <Scope::<u8> value={7}><Host/></Scope> });
    assert!(reconcile_multi(Some(&[&tree()]), &[&tree()]).is_empty());
}
