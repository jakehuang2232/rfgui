use super::*;

use crate::ui::{
    NodeRef, State, batch_state_updates, component, render_root, use_node_ref, use_state,
};
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::{
    Image as HostImage, ImageSource, Svg as HostSvg, SvgSource, Text as HostText,
    TextArea as HostTextArea,
};
use std::cell::RefCell;
use std::sync::Arc;

fn rendered(tree: &RsxNode) -> Viewport {
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);
    viewport.render_rsx(tree).expect("render");
    viewport
}

fn bound(viewport: &Viewport, node_ref: &NodeRef) -> Option<NodeKey> {
    viewport.scene.node_arena.resolve_node_ref(node_ref)
}

fn element_is<T: 'static>(arena: &NodeArena, key: NodeKey) -> bool {
    arena
        .get(key)
        .is_some_and(|node| node.element.as_any().is::<T>())
}

fn is_descendant_of(arena: &NodeArena, mut key: NodeKey, ancestor: NodeKey) -> bool {
    while let Some(parent) = arena.get(key).and_then(|node| node.parent()) {
        if parent == ancestor {
            return true;
        }
        key = parent;
    }
    false
}

fn rgba_source() -> ImageSource {
    ImageSource::Rgba {
        width: 1,
        height: 1,
        pixels: Arc::from(vec![255_u8; 4]),
    }
}

fn svg_source() -> SvgSource {
    SvgSource::Content(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"></svg>"#.to_string(),
    )
}

#[test]
fn every_host_tag_binds_its_node_ref() {
    use crate::view::base_component as host;
    let refs: Vec<NodeRef> = (0..5).map(|_| NodeRef::new()).collect();
    let tree = rsx! {
        <HostElement node_ref={refs[0].clone()}>
            <HostText node_ref={refs[1].clone()}>"text"</HostText>
            <HostTextArea node_ref={refs[2].clone()} content={"edit"} />
            <HostImage node_ref={refs[3].clone()} source={rgba_source()} />
            <HostSvg node_ref={refs[4].clone()} source={svg_source()} />
        </HostElement>
    };
    let viewport = rendered(&tree);
    let arena = &viewport.scene.node_arena;
    let root = viewport.scene.ui_root_keys[0];
    let children = arena.children_of(root);
    assert_eq!(bound(&viewport, &refs[0]), Some(root));
    for (node_ref, child) in refs[1..].iter().zip(children.iter()) {
        assert_eq!(bound(&viewport, node_ref), Some(*child));
    }
    assert!(element_is::<host::Text>(arena, children[0]));
    assert!(element_is::<host::TextArea>(arena, children[1]));
    assert!(element_is::<host::Image>(arena, children[2]));
    assert!(element_is::<host::Svg>(arena, children[3]));
}

#[test]
fn node_ref_resolves_to_nothing_after_unmount() {
    let node_ref = NodeRef::new();
    let mut viewport = rendered(&rsx! {
        <HostElement><HostElement node_ref={node_ref.clone()} /></HostElement>
    });
    assert!(bound(&viewport, &node_ref).is_some());
    viewport
        .render_rsx(&rsx! { <HostElement /> })
        .expect("unmount render");
    assert_eq!(bound(&viewport, &node_ref), None);
}

#[test]
fn node_ref_follows_its_element_to_a_new_node() {
    let node_ref = NodeRef::new();
    let element =
        |label: &str| rsx! { <HostElement node_ref={node_ref.clone()}>{label}</HostElement> };
    let mut viewport = rendered(&element("first"));
    let first = viewport.scene.ui_root_keys[0];
    assert_eq!(bound(&viewport, &node_ref), Some(first));

    // Cold rebuild: the same element is committed to a new node.
    viewport.set_use_incremental_commit(false);
    viewport
        .render_rsx(&element("rebuilt"))
        .expect("cold rebuild");
    let rebuilt = viewport.scene.ui_root_keys[0];
    assert_ne!(rebuilt, first);
    assert_eq!(bound(&viewport, &node_ref), Some(rebuilt));

    // Replacement: a different host type takes over the ref.
    viewport.set_use_incremental_commit(true);
    viewport
        .render_rsx(&rsx! { <HostText node_ref={node_ref.clone()}>"replaced"</HostText> })
        .expect("replace root");
    let replaced = viewport.scene.ui_root_keys[0];
    assert_ne!(replaced, rebuilt);
    assert_eq!(bound(&viewport, &node_ref), Some(replaced));
}

#[test]
fn node_ref_moves_between_elements_without_a_warning() {
    let node_ref = NodeRef::new();
    let tree = |first: bool| {
        let (a, b) = if first {
            (Some(node_ref.clone()), None)
        } else {
            (None, Some(node_ref.clone()))
        };
        host_el()
            .with_child(HostElement::host_node(
                crate::view::ElementPropSchema {
                    node_ref: a,
                    ..Default::default()
                },
                Vec::new(),
            ))
            .with_child(HostElement::host_node(
                crate::view::ElementPropSchema {
                    node_ref: b,
                    ..Default::default()
                },
                Vec::new(),
            ))
    };
    let mut viewport = rendered(&tree(true));
    let root = viewport.scene.ui_root_keys[0];
    let children = viewport.scene.node_arena.children_of(root);
    assert_eq!(bound(&viewport, &node_ref), Some(children[0]));

    // Forward the new binding lands after the old one is dropped; backward
    // it lands first. Neither is a conflict.
    viewport.render_rsx(&tree(false)).expect("move forward");
    assert_eq!(viewport.scene.node_arena.children_of(root), children);
    assert_eq!(bound(&viewport, &node_ref), Some(children[1]));
    viewport.render_rsx(&tree(true)).expect("move back");
    assert_eq!(bound(&viewport, &node_ref), Some(children[0]));
    assert_eq!(viewport.scene.node_arena.node_ref_conflict_reports(), 0);
}

#[test]
fn node_ref_on_two_elements_binds_the_last_and_warns_once() {
    let node_ref = NodeRef::new();
    let tree = |label: &str| {
        rsx! {
            <HostElement>
                <HostElement node_ref={node_ref.clone()} />
                <HostElement node_ref={node_ref.clone()} />
                {label}
            </HostElement>
        }
    };
    let mut viewport = rendered(&tree("first"));
    let root = viewport.scene.ui_root_keys[0];
    let last = viewport.scene.node_arena.children_of(root)[1];
    assert_eq!(bound(&viewport, &node_ref), Some(last));
    assert_eq!(viewport.scene.node_arena.node_ref_conflict_reports(), 1);

    // A cold rebuild commits both again; the conflict is not reported twice.
    viewport.set_use_incremental_commit(false);
    viewport.render_rsx(&tree("rebuilt")).expect("cold rebuild");
    let rebuilt = viewport
        .scene
        .node_arena
        .children_of(viewport.scene.ui_root_keys[0])[1];
    assert_ne!(rebuilt, last);
    assert_eq!(bound(&viewport, &node_ref), Some(rebuilt));
    assert_eq!(viewport.scene.node_arena.node_ref_conflict_reports(), 1);
}

#[test]
fn node_ref_only_update_leaves_the_element_untouched() {
    let first = NodeRef::new();
    let second = NodeRef::new();
    let mut viewport = rendered(&rsx! { <HostElement node_ref={first.clone()} /> });
    let root = viewport.scene.ui_root_keys[0];
    let revision = viewport.scene.node_arena.mutation_revision(root);

    viewport
        .render_rsx(&rsx! { <HostElement node_ref={second.clone()} /> })
        .expect("swap ref");
    assert_eq!(viewport.scene.ui_root_keys, vec![root]);
    assert_eq!(bound(&viewport, &second), Some(root));
    assert_eq!(bound(&viewport, &first), None);
    assert_eq!(viewport.scene.node_arena.mutation_revision(root), revision);

    viewport
        .render_rsx(&rsx! { <HostElement /> })
        .expect("drop ref");
    assert_eq!(bound(&viewport, &second), None);
    assert_eq!(viewport.scene.node_arena.mutation_revision(root), revision);
}

thread_local! {
    static PROBE_REFS: RefCell<Vec<NodeRef>> = const { RefCell::new(Vec::new()) };
    static PROBE_TICK: RefCell<Option<State<u32>>> = const { RefCell::new(None) };
}

#[component]
fn NodeRefProbe() -> RsxNode {
    let node_ref = use_node_ref();
    let tick = use_state(|| 0_u32);
    PROBE_REFS.with(|refs| refs.borrow_mut().push(node_ref.clone()));
    PROBE_TICK.with(|slot| *slot.borrow_mut() = Some(tick.clone()));
    rsx! { <HostElement node_ref={node_ref}>{tick.get().to_string()}</HostElement> }
}

#[component]
fn NodeRefProbeParent(label: u32) -> RsxNode {
    rsx! { <HostElement><NodeRefProbe />{label.to_string()}</HostElement> }
}

#[test]
fn use_node_ref_keeps_one_binding_across_memo_hits_and_rerenders() {
    let tree = |label: u32| render_root(|| rsx! { <NodeRefProbeParent label={label} /> });
    let mut viewport = rendered(&tree(0));
    let node_ref = PROBE_REFS.with(|refs| refs.borrow()[0].clone());
    let probe = bound(&viewport, &node_ref).expect("probe bound");

    // The parent renders again; the probe is a memo hit.
    viewport.render_rsx(&tree(1)).expect("parent rerender");
    assert_eq!(PROBE_REFS.with(|refs| refs.borrow().len()), 1);
    assert_eq!(bound(&viewport, &node_ref), Some(probe));

    // The probe renders again and gets the same handle.
    let tick = PROBE_TICK.with(|slot| slot.borrow().clone().expect("probe state"));
    batch_state_updates(|| tick.set(1));
    viewport.render_rsx(&tree(1)).expect("probe rerender");
    PROBE_REFS.with(|refs| {
        let refs = refs.borrow();
        assert_eq!(refs.len(), 2);
        assert_eq!(refs[1], refs[0]);
    });
    assert_eq!(bound(&viewport, &node_ref), Some(probe));
}

#[test]
fn node_ref_binds_inside_image_and_svg_slots() {
    let refs: Vec<NodeRef> = (0..4).map(|_| NodeRef::new()).collect();
    let slot = |node_ref: &NodeRef| rsx! { <HostElement node_ref={node_ref.clone()} /> };
    let viewport = rendered(&rsx! {
        <HostElement>
            <HostImage source={rgba_source()} loading={slot(&refs[0])} error={slot(&refs[1])} />
            <HostSvg source={svg_source()} loading={slot(&refs[2])} error={slot(&refs[3])} />
        </HostElement>
    });
    let arena = &viewport.scene.node_arena;
    let hosts = arena.children_of(viewport.scene.ui_root_keys[0]);
    for (index, node_ref) in refs.iter().enumerate() {
        let key = bound(&viewport, node_ref).expect("slot element bound");
        assert!(is_descendant_of(arena, key, hosts[index / 2]));
    }
}

#[test]
fn node_ref_binds_and_rebinds_inside_text_area_projection() {
    use crate::view::base_component::TextArea as TextAreaHost;
    let tree = |node_ref: NodeRef| {
        let renderer = crate::ui::on_text_area_render(move |render| {
            let node_ref = node_ref.clone();
            render.atom(
                2..5,
                HostElement::host_node(
                    crate::view::ElementPropSchema {
                        node_ref: Some(node_ref.clone()),
                        ..Default::default()
                    },
                    vec![RsxNode::text("XYZ")],
                ),
            );
        });
        rsx! { <HostTextArea content={"abXYZcd"} on_render={renderer} /> }
    };
    let first = NodeRef::new();
    let second = NodeRef::new();
    let mut viewport = rendered(&tree(first.clone()));
    run_layout_for_test(&mut viewport, 400.0, 200.0);
    let text_area = viewport.scene.ui_root_keys[0];
    assert!(element_is::<TextAreaHost>(
        &viewport.scene.node_arena,
        text_area
    ));
    let projected = bound(&viewport, &first).expect("projection element bound");
    assert!(is_descendant_of(
        &viewport.scene.node_arena,
        projected,
        text_area
    ));

    // The projection reconciles in place and only the ref changes.
    viewport.render_rsx(&tree(second.clone())).expect("new ref");
    run_layout_for_test(&mut viewport, 400.0, 200.0);
    assert_eq!(bound(&viewport, &second), Some(projected));
    assert_eq!(bound(&viewport, &first), None);
}
