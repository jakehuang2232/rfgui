use super::*;
use accesskit_consumer::{NodeRef, Tree, TreeChangeHandler};
use rfgui::ui::{ClickEvent, EventSource, KeyboardActivation, Semantics, rsx};
use rfgui::view::{Element, TextArea, Viewport};
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
struct Changes {
    removed: usize,
    focus: usize,
}

impl TreeChangeHandler for Changes {
    fn node_added(&mut self, _: &NodeRef) {}
    fn node_updated(&mut self, _: &NodeRef, _: &NodeRef) {}
    fn focus_moved(&mut self, _: Option<&NodeRef>, _: Option<&NodeRef>) {
        self.focus += 1;
    }
    fn node_removed(&mut self, _: &NodeRef) {
        self.removed += 1;
    }
}

fn request(target_node: NodeId, action: Action) -> ActionRequest {
    ActionRequest {
        target_tree: TreeId::ROOT,
        target_node,
        action,
        data: None,
    }
}

/// As the viewport does before a frame.
fn dispatch(adapter: &Projection, view: &mut Viewport, request: ActionRequest) -> bool {
    match adapter.translate(request) {
        Some(AccessibilityRequest::Action { target, action }) => {
            view.dispatch_semantic_action(&target, action)
        }
        Some(AccessibilityRequest::Select {
            editor,
            anchor,
            focus,
        }) => view.set_semantic_selection(&editor, anchor, focus),
        _ => false,
    }
}

#[test]
fn accesskit_consumer_applies_focus_geometry_modal_and_retirement_updates() {
    let clicks = Rc::new(Cell::new(0));
    let count = clicks.clone();
    let mut view = Viewport::new();
    view.set_size(640, 480);
    view.render_rsx(&rsx! {
        <Element focusable keyboard_activation={KeyboardActivation::Button}
            on_click={move |event:&mut ClickEvent| {
                assert_eq!(event.meta.source(),EventSource::Accessibility);
                count.set(count.get()+1);
            }}>"Open"</Element>
    })
    .unwrap();
    let mut adapter = Projection::default();
    let first = adapter.update(view.semantic_tree());
    let target = first
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button)
        .unwrap()
        .0;
    let mut tree = Tree::new(first, true);
    assert!(adapter.update(view.semantic_tree()).nodes.is_empty());
    assert!(dispatch(
        &adapter,
        &mut view,
        request(target, Action::Focus)
    ));
    let mut changes = Changes::default();
    tree.update_and_process_changes(adapter.update(view.semantic_tree()), &mut changes);
    assert_eq!(
        tree.state().focus().unwrap().label().as_deref(),
        Some("Open")
    );
    assert_eq!(changes.focus, 1);
    assert!(dispatch(
        &adapter,
        &mut view,
        request(target, Action::Click)
    ));
    assert_eq!(clicks.get(), 1);
    view.set_scale_factor(2.);
    let scaled = adapter.update(view.semantic_tree());
    assert_eq!(scaled.nodes.len(), 1);
    assert_eq!(scaled.nodes[0].1.transform(), Some(&Affine::scale(2.)));
    tree.update_and_process_changes(scaled, &mut changes);
    view.render_rsx(&rsx! {
        <Element modal semantics={Semantics::new(AriaRole::Dialog).label("Edit")}>
            <TextArea read_only multiline={false} placeholder="Field" content="臺灣"/>
        </Element>
    })
    .unwrap();
    assert!(!dispatch(
        &adapter,
        &mut view,
        request(target, Action::Click)
    ));
    tree.update_and_process_changes(adapter.update(view.semantic_tree()), &mut changes);
    assert_eq!(changes.removed, 1);
    assert!(
        tree.state()
            .node_by_tree_local_id(target, TreeId::ROOT)
            .is_none()
    );
    let field = tree.state().focus().unwrap();
    assert_eq!(field.role(), Role::TextInput);
    assert_eq!(field.value().as_deref(), Some("臺灣"));
    assert!(!dispatch(
        &adapter,
        &mut view,
        request(target, Action::Focus)
    ));
    assert_eq!(clicks.get(), 1);
}

#[test]
fn reactivation_returns_a_full_tree_and_never_reuses_retired_platform_ids() {
    let mut view = Viewport::new();
    view.render_rsx(&rsx! {<Element focusable/>}).unwrap();
    let mut adapter = Projection::default();
    let first = adapter.update(view.semantic_tree());
    let old = first.nodes[0].1.children()[0];
    adapter.reset();
    let next = adapter.update(view.semantic_tree());
    assert!(next.tree.is_some());
    let new = next.nodes[0].1.children()[0];
    assert_ne!(old, new);
    assert!(!dispatch(&adapter, &mut view, request(old, Action::Focus)));
    assert!(dispatch(&adapter, &mut view, request(new, Action::Focus)));
    assert_eq!(adapter.update(view.semantic_tree()).focus, new);
}

#[test]
fn native_callbacks_only_queue_actions_and_reset_discards_pending_work() {
    let mut callback = Handler {
        wake: Arc::new(|| {}),
        inbox: Arc::default(),
    };
    assert!(callback.request_initial_tree().is_none());
    {
        let mut inbox = callback.inbox.lock().unwrap();
        assert!(inbox.active && std::mem::take(&mut inbox.reset));
    }
    callback.do_action(request(NodeId(1), Action::Click));
    assert_eq!(callback.inbox.lock().unwrap().requests.len(), 1);
    callback.deactivate_accessibility();
    let inbox = callback.inbox.lock().unwrap();
    assert!(inbox.reset && !inbox.active);
    assert!(inbox.requests.is_empty());
}

#[test]
fn native_text_positions_preserve_unicode_and_selection_direction_and_reject_old_runs() {
    let mut view = Viewport::new();
    view.render_rsx(&rsx! {<TextArea auto_focus content={"A🦀\n中文\n"}/>})
        .unwrap();
    let mut adapter = Projection::default();
    let first = adapter.update(view.semantic_tree());
    let field = first.focus;
    let runs = first
        .nodes
        .iter()
        .find(|(id, _)| *id == field)
        .unwrap()
        .1
        .children();
    assert_eq!(runs.len(), 3);
    let selection = accesskit::TextSelection {
        anchor: accesskit::TextPosition {
            node: runs[1],
            character_index: 2,
        },
        focus: accesskit::TextPosition {
            node: runs[0],
            character_index: 1,
        },
    };
    let command = || ActionRequest {
        data: Some(accesskit::ActionData::SetTextSelection(selection)),
        ..request(field, Action::SetTextSelection)
    };
    let mut tree = Tree::new(first, true);
    assert!(dispatch(&adapter, &mut view, command()));
    let mut changes = Changes::default();
    let selection_update = adapter.update(view.semantic_tree());
    assert_eq!(selection_update.nodes.len(), 1);
    tree.update_and_process_changes(selection_update, &mut changes);
    let editor = tree.state().focus().unwrap();
    assert_eq!(editor.raw_text_selection(), Some(&selection));
    assert_eq!(editor.text_selection().unwrap().text(), "🦀\n中文");
    view.dispatch_text_input_event("X".into());
    assert!(!dispatch(&adapter, &mut view, command()));
    tree.update_and_process_changes(adapter.update(view.semantic_tree()), &mut changes);
    assert_eq!(
        tree.state().focus().unwrap().value().as_deref(),
        Some("AX\n")
    );
    assert!(!dispatch(&adapter, &mut view, command()));
}

#[test]
fn collection_metadata_uses_logical_indices_in_accesskit() {
    let mut view = Viewport::new();
    view.set_size(320, 240);
    view.render_rsx(&rsx!{
        <Element semantics={Semantics::new(AriaRole::Tree).collection(100_000)}>
            <Element semantics={Semantics{level:Some(2),..Semantics::new(AriaRole::TreeItem).item(50_000,100_000)}}/>
        </Element>
    }).unwrap();
    let update = Projection::default().update(view.semantic_tree());
    let node = |role| {
        &update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == role)
            .unwrap()
            .1
    };
    assert_eq!(node(Role::Tree).size_of_set(), Some(100_000));
    assert_eq!(node(Role::TreeItem).position_in_set(), Some(50_000));
    assert_eq!(node(Role::TreeItem).level(), Some(1));
    assert_eq!(node(Role::TreeItem).size_of_set(), None);
    let _tree = Tree::new(update, true);
}

#[test]
fn expand_and_collapse_only_change_the_other_state() {
    let open = rfgui::ui::Binding::new(false);
    let mut view = Viewport::new();
    let mut adapter = Projection::default();
    let mut ask = |action| {
        let toggled = open.clone();
        view.render_rsx(&rsx! {
            <Element focusable keyboard_activation={KeyboardActivation::Button}
                semantics={Semantics::new(AriaRole::Button).expanded(open.get_committed())}
                on_click={move |_: &mut ClickEvent| toggled.update(|open| *open = !*open)}/>
        })
        .unwrap();
        // The whole tree each time, to read the node.
        adapter.reset();
        let update = adapter.update(view.semantic_tree());
        let (id, node) = &update.nodes[1];
        assert_eq!(node.is_expanded(), Some(open.get_committed()));
        let offered = node.supports_action(action);
        assert_eq!(dispatch(&adapter, &mut view, request(*id, action)), offered);
        (offered, open.get_committed())
    };
    assert_eq!(ask(Action::Collapse), (false, false));
    assert_eq!(ask(Action::Expand), (true, true));
    assert_eq!(ask(Action::Expand), (false, true));
    assert_eq!(ask(Action::Collapse), (true, false));
}
