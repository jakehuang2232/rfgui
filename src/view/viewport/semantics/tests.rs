use super::*;
use crate::style::{Layout, Length, ScrollDirection};
use crate::ui::{FocusEvent, KeyboardActivation, NodeRef, rsx};
use crate::view::{Element as Host, Image, ImageSource, Svg, SvgSource, Text, TextArea};
use std::{cell::RefCell, rc::Rc};

fn mount(tree: RsxNode) -> Viewport {
    let mut view = Viewport::new();
    view.set_use_incremental_commit(true);
    view.set_size(320, 200);
    view.render_rsx(&tree).unwrap();
    view.run_layout_pass();
    view
}

fn named<'a>(tree: &'a SemanticTree, label: &str) -> &'a SemanticNode {
    tree.nodes()
        .iter()
        .find(|node| node.properties.label.as_deref() == Some(label))
        .unwrap()
}

#[test]
fn flattens_layout_wrappers_and_coalesces_control_text_in_reading_order() {
    let view = mount(rsx! {
        <Host>
            <Text semantics={Semantics::new(AriaRole::Heading)}>"Menu"</Text>
            <Host focusable keyboard_activation={KeyboardActivation::Button}>
                <Host><Text>"Save"</Text></Host><Text>"file"</Text>
            </Host>
            <Host inert><Text>"Hidden"</Text></Host>
            <Host disabled><Host focusable semantics={Semantics::new(AriaRole::Checkbox).label("Skip").checked(false)}/></Host>
        </Host>
    });
    let tree = view.semantic_tree();
    assert_eq!(tree.nodes().len(), 3);
    let labels: Vec<_> = tree
        .roots()
        .iter()
        .map(|id| tree.get(id).unwrap().properties.label.as_deref().unwrap())
        .collect();
    assert_eq!(labels, ["Menu", "Save file", "Skip"]);
    assert_eq!(named(&tree, "Menu").properties.role, AriaRole::Heading);
    assert_eq!(named(&tree, "Save file").actions, [SemanticAction::Focus]);
    let skip = named(&tree, "Skip");
    assert!(skip.disabled && skip.actions.is_empty());
    assert_eq!(skip.properties.checked, Some(false));
}

#[test]
fn images_are_decorative_until_named_and_support_both_host_schemas() {
    let src = || ImageSource::Rgba {
        width: 1,
        height: 1,
        pixels: Arc::from(vec![255_u8; 4]),
    };
    let view = mount(rsx! {
        <Host>
            <Image source={src()}/>
            <Image source={src()} semantics={Semantics::new(AriaRole::Image).label("Avatar")}/>
            <Svg source={SvgSource::Content("<svg width='4' height='4'/>".into())}
                semantics={Semantics::new(AriaRole::Image).label("Map").description("Exit on the left")}/>
        </Host>
    });
    let tree = view.semantic_tree();
    assert_eq!(tree.nodes().len(), 2);
    assert_eq!(named(&tree, "Avatar").properties.role, AriaRole::Image);
    assert_eq!(
        named(&tree, "Map").properties.description.as_deref(),
        Some("Exit on the left")
    );
}

#[test]
fn callbacks_see_the_committed_role_and_accessibility_does_not_impersonate_a_key() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let (focus, click) = (events.clone(), events.clone());
    let mut view = mount(rsx! {
        <Host focusable semantics={Semantics::new(AriaRole::Switch).label("Power")}
            on_focus={move |e:&mut FocusEvent| focus.borrow_mut().push((e.meta.source(), e.meta.target().role()))}
            on_click={move |e:&mut ClickEvent| {
                assert!(e.is_activation());
                assert_eq!(e.activation_key(), None);
                assert_eq!(e.pointer.button, None);
                assert_eq!(e.click_count, 0);
                click.borrow_mut().push((e.meta.source(), e.meta.current_target().role()));
            }}/>
    });
    let tree = view.semantic_tree();
    let target = named(&tree, "Power");
    assert!(view.dispatch_semantic_action(&target.id, SemanticAction::Focus));
    assert!(view.dispatch_semantic_action(&target.id, SemanticAction::Activate));
    assert_eq!(
        *events.borrow(),
        [(EventSource::Accessibility, Some(AriaRole::Switch)); 2]
    );
    let after = view.semantic_tree();
    assert_eq!(after.focused(), Some(&target.id));
    assert!(after.get(&target.id).unwrap().focused);
    assert_eq!(after.changes_since(&tree).focused, Some(Some(&target.id)));
    view.set_host_focus(false);
    let inactive = view.semantic_tree();
    assert_eq!(inactive.changes_since(&after).focused, Some(None));
    assert!(inactive.nodes()[0].actions.is_empty());
    assert!(!view.dispatch_semantic_action(&target.id, SemanticAction::Activate));
    assert_eq!(events.borrow().len(), 2);
}

#[test]
fn ids_reject_other_viewports_lost_eligibility_and_recycled_slots() {
    let make = |disabled: bool| rsx! {<Host focusable disabled={disabled} semantics={Semantics::new(AriaRole::Button)} on_click={|_: &mut ClickEvent| panic!("stale")}/>};
    let mut a = mount(make(false));
    let mut b = mount(make(false));
    let tree = a.semantic_tree();
    let id = &tree.roots()[0];
    let other = b.semantic_tree();
    assert_eq!(id.key, other.roots()[0].key);
    assert_ne!(id, &other.roots()[0]);
    assert!(other.get(id).is_none());
    assert!(!b.dispatch_semantic_action(id, SemanticAction::Focus));
    assert!(!b.dispatch_semantic_action(id, SemanticAction::Activate));
    a.render_rsx(&make(true)).unwrap();
    assert!(a.semantic_tree().get(id).unwrap().disabled);
    assert!(!a.dispatch_semantic_action(id, SemanticAction::Activate));
    a.render_rsx(&rsx! {<Text>"New"</Text>}).unwrap();
    a.render_rsx(&make(false)).unwrap();
    assert!(!a.dispatch_semantic_action(id, SemanticAction::Focus));
    assert!(!a.dispatch_semantic_action(id, SemanticAction::Activate));
}

#[test]
fn role_changes_retire_capabilities_even_after_a_round_trip() {
    let build = |role| {
        rsx! {
            <Host focusable semantics={Semantics::new(role)} on_click={|_: &mut ClickEvent| {}}/>
        }
    };
    let mut view = mount(build(AriaRole::Button));
    let first = view.semantic_tree();
    let old = &first.roots()[0];
    for role in [AriaRole::Switch, AriaRole::Button] {
        view.render_rsx(&build(role)).unwrap();
        let next = view.semantic_tree();
        assert_eq!(old.key, next.roots()[0].key);
        assert_ne!(old, &next.roots()[0]);
        assert!(!view.dispatch_semantic_action(old, SemanticAction::Activate));
        assert!(view.dispatch_semantic_action(&next.roots()[0], SemanticAction::Activate));
        assert_eq!(next.changes_since(&first).removed, [old.clone()]);
    }
}

#[test]
fn incremental_metadata_changes_and_removal_emit_only_affected_nodes() {
    let build = |name: &str| {
        rsx! {
            <Host semantics={Semantics::new(AriaRole::Region)}>
                <Host semantics={Semantics::new(AriaRole::Heading).label(name)}/>
                <Text>"body"</Text>
            </Host>
        }
    };
    let mut view = mount(build("One"));
    let first = view.semantic_tree();
    assert_eq!(
        first.changes_since(&SemanticTree::default()).updated.len(),
        3
    );
    view.render_rsx(&build("One")).unwrap();
    assert!(view.semantic_tree().changes_since(&first).is_empty());
    view.render_rsx(&build("Two")).unwrap();
    let second = view.semantic_tree();
    let changes = second.changes_since(&first);
    assert_eq!(changes.updated, [named(&second, "Two")]);
    assert_eq!(named(&first, "One").id, named(&second, "Two").id);
    assert!(changes.roots.is_none() && changes.removed.is_empty());
    view.render_rsx(&rsx! {
        <Host semantics={Semantics::new(AriaRole::Region)}>
            <Host/><Text>"body"</Text>
        </Host>
    })
    .unwrap();
    let last = view.semantic_tree();
    let delta = last.changes_since(&second);
    assert_eq!(delta.removed, [named(&second, "Two").id.clone()]);
    assert_eq!(delta.updated.len(), 1);
    assert_eq!(delta.updated[0].children, [named(&last, "body").id.clone()]);
}

#[test]
fn modal_owns_an_earlier_detached_popup_and_blocks_background_actions() {
    let dialog = NodeRef::new();
    let background = || rsx! {<Host key="bg" focusable semantics={Semantics::new(AriaRole::Button).label("Outside")}/>};
    let mut view = mount(background());
    let before = view.semantic_tree();
    let id = &named(&before, "Outside").id;
    view.render_rsx(&RsxNode::fragment(vec![
        background(),
        rsx! {<Host scope_owner={dialog.clone()}><Text>"Popup"</Text></Host>},
        rsx! {<Host><Host modal node_ref={dialog.clone()}><TextArea placeholder="Inside"/></Host></Host>},
    ])).unwrap();
    let tree = view.semantic_tree();
    assert_eq!(tree.roots().len(), 1);
    let root = tree.get(&tree.roots()[0]).unwrap();
    assert!(root.modal);
    assert_eq!(root.properties.role, AriaRole::Dialog);
    assert!(root.children.contains(&named(&tree, "Popup").id));
    assert!(root.children.contains(&named(&tree, "Inside").id));
    assert!(tree.get(id).is_none());
    assert!(!view.dispatch_semantic_action(id, SemanticAction::Focus));
}

#[test]
fn editor_exposes_live_committed_text_and_directional_selection_in_character_units() {
    let mut view = mount(rsx! {
        <TextArea auto_focus content="A🦀字" multiline={false} placeholder="Editor"/>
    });
    let before = view.semantic_tree();
    let initial = named(&before, "Editor");
    assert!(!view.set_semantic_selection(initial, 4, 1));
    assert!(view.set_semantic_selection(initial, 3, 1));
    let tree = view.semantic_tree();
    assert_eq!(tree.nodes().len(), 1);
    let area = named(&tree, "Editor");
    assert_eq!(area.properties.value.as_deref(), Some("A🦀字"));
    assert_eq!(
        area.editor,
        Some(SemanticEditor {
            read_only: false,
            multiline: false,
            anchor: 3,
            focus: 1
        })
    );
    let session = view.begin_ime_session().unwrap();
    assert!(!view.set_semantic_selection(area, 0, 1));
    view.finish_ime_session(&session, String::new());
    view.dispatch_text_input_event("語".into());
    assert!(!view.set_semantic_selection(area, 0, 1));
    let next = view.semantic_tree();
    assert_eq!(
        next.get(&area.id).unwrap().properties.value.as_deref(),
        Some("A語")
    );
    assert_eq!(next.changes_since(&tree).updated.len(), 1);
}

#[test]
fn scroll_updates_bounds_without_changing_identity() {
    let view = mount(rsx! {
        <Host style={{width:Length::px(280.),height:Length::px(90.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
            <Host style={{width:Length::px(280.),layout:Layout::flow().column()}}>
                <TextArea read_only placeholder="Name" style={{width:Length::px(200.),height:Length::px(44.)}}/>
                <Host style={{width:Length::px(270.),height:Length::px(250.)}}/>
            </Host>
        </Host>
    });
    let first = view.semantic_tree();
    let root = view.node_arena().roots()[0];
    let stable = view.node_arena().get(root).unwrap().element.stable_id();
    set_scroll_offset_by_id(view.node_arena(), root, stable, (0., 12.));
    let second = view.semantic_tree();
    let area = named(&first, "Name");
    assert!(area.editor.as_ref().unwrap().read_only);
    let moved = second.get(&area.id).unwrap();
    assert_eq!(moved.bounds.y, area.bounds.y - 12.);
    assert_eq!(second.changes_since(&first).updated, [moved]);
}

#[test]
fn active_composition_and_capture_reject_late_activation_requests() {
    let mut view = mount(rsx! {
        <Host>
            <TextArea auto_focus/>
            <Host focusable keyboard_activation={KeyboardActivation::Button}
                on_click={|_:&mut ClickEvent| panic!("action should have been rejected")}> "Submit" </Host>
        </Host>
    });
    let tree = view.semantic_tree();
    let target = &named(&tree, "Submit").id;
    let editor = view.focused_node_id().unwrap();
    assert!(
        tree.get(target)
            .unwrap()
            .actions
            .contains(&SemanticAction::Activate)
    );
    let session = view.begin_ime_session().unwrap();
    assert!(!view.dispatch_semantic_action(target, SemanticAction::Activate));
    assert!(view.is_current_ime_session(&session));
    view.finish_ime_session(&session, String::new());
    view.set_keyboard_capture(Some(editor));
    assert!(!view.dispatch_semantic_action(target, SemanticAction::Activate));
    assert!(
        !view
            .semantic_tree()
            .get(target)
            .unwrap()
            .actions
            .contains(&SemanticAction::Activate)
    );
}

#[test]
fn changing_the_order_preserves_ids_and_reports_the_changed_parent() {
    let build = |reverse: bool| {
        let x = rsx! {<Host key="x" focusable semantics={Semantics::new(AriaRole::Button).label("X")}/>};
        let y = rsx! {<Host key="y" focusable semantics={Semantics::new(AriaRole::Button).label("Y")}/>};
        let children = if reverse { vec![y, x] } else { vec![x, y] };
        rsx! {<Host semantics={Semantics::new(AriaRole::Group)}>{children}</Host>}
    };
    let mut view = mount(build(false));
    let before = view.semantic_tree();
    view.render_rsx(&build(true)).unwrap();
    let after = view.semantic_tree();
    let delta = after.changes_since(&before);
    assert_eq!(delta.updated.len(), 1);
    assert_eq!(
        delta.updated[0].children,
        [
            named(&before, "Y").id.clone(),
            named(&before, "X").id.clone()
        ]
    );
    assert!(delta.removed.is_empty() && delta.roots.is_none());
}

#[test]
#[ignore = "F9 release timings for snapshot and platform delta generation"]
fn semantic_tree_scale() {
    for count in [100, 1_000, 10_000] {
        let mut root = rsx! {<Host/>};
        root.children_mut().unwrap().extend((0..count).map(|index| {
            rsx!{<Host focusable semantics={Semantics::new(AriaRole::Button).label(format!("Row {index}"))}/>}
        }));
        let mut view = Viewport::new();
        view.render_rsx(&root).unwrap();
        assert!(view.focus_next());
        let mut previous = view.semantic_tree();
        assert_eq!(previous.nodes().len(), count);
        assert!(view.semantic_tree().changes_since(&previous).is_empty());
        let mut samples = Vec::new();
        for _ in 0..50 {
            assert!(view.focus_next());
            let start = Instant::now();
            let current = view.semantic_tree();
            let changes = current.changes_since(&previous);
            samples.push(start.elapsed());
            assert_eq!(changes.updated.len(), 2);
            assert!(changes.removed.is_empty() && changes.roots.is_none());
            assert_eq!(changes.focused, Some(current.focused()));
            previous = current;
        }
        samples.sort_unstable();
        println!(
            "semantic nodes={count} samples=50 updated=2 p50_ns={} p95_ns={}",
            samples[24].as_nanos(),
            samples[47].as_nanos()
        );
    }
}

#[test]
fn ordinary_mount_and_focus_do_not_project_an_unobserved_tree() {
    let (view, deferred) = crate::ui::profile_ui_work(|| {
        let mut view = mount(rsx! {<Host><Host focusable/><Text>"Info"</Text></Host>});
        assert!(view.focus_next());
        view
    });
    assert_eq!(deferred.semantic_observations, 0);
    let (snapshot, observed) = crate::ui::profile_ui_work(|| view.semantic_tree());
    assert_eq!(snapshot.nodes().len(), 2);
    assert_eq!(observed.semantic_observations, 3);
}
