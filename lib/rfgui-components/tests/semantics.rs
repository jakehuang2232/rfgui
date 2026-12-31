//! Public accessibility API exercised against rendered components.
use rfgui::platform::{Key, Modifiers, PlatformKeyEvent};
use rfgui::ui::{AriaRole, Binding, ClickEvent, EventSource, RsxNode, render_root, rsx};
use rfgui::view::{Element, SemanticAction, SemanticNode, SemanticTree, Viewport};
use rfgui_components::{
    Accordion, BranchNode, Button, Checkbox, IconButton, NumberField, Select, Slider, Switch,
    ToggleButton, TreeNode, TreeView,
};
use std::{cell::Cell, rc::Rc};

fn draw(view: &mut Viewport, build: impl FnOnce() -> RsxNode) -> SemanticTree {
    let tree = view.with_ui_runtime(|| render_root(build));
    view.render_rsx(&tree).unwrap();
    view.semantic_tree()
}

fn named<'a>(tree: &'a SemanticTree, label: &str) -> &'a SemanticNode {
    tree.nodes()
        .iter()
        .find(|n| n.properties.label.as_deref() == Some(label))
        .unwrap_or_else(|| {
            panic!(
                "missing {label} in {:?}",
                tree.nodes()
                    .iter()
                    .map(|n| &n.properties)
                    .collect::<Vec<_>>()
            )
        })
}

#[test]
fn activate_reaches_repeat_and_toggle_controls_once() {
    let calls = Rc::new(Cell::new(0));
    let checked = Binding::new(false);
    let form = || {
        let count = calls.clone();
        rsx! {
            <Element>
                <Button repeat on_click={move |e:&mut ClickEvent| {
                    assert_eq!(e.meta.source(), EventSource::Accessibility);
                    count.set(count.get()+1);
                }}>"Save"</Button>
                <IconButton accessible_name="Delete" disabled>"x"</IconButton>
                <Checkbox label="Sync" binding={checked.clone()}/>
                <Switch label="Public" checked/>
                <ToggleButton selected>"Bold"</ToggleButton>
            </Element>
        }
    };
    let mut view = Viewport::new();
    view.set_use_incremental_commit(true);
    let tree = draw(&mut view, form);
    assert!(named(&tree, "Delete").disabled);
    assert_eq!(named(&tree, "Public").properties.role, AriaRole::Switch);
    assert_eq!(named(&tree, "Public").properties.checked, Some(true));
    assert_eq!(named(&tree, "Bold").properties.selected, Some(true));
    let check = named(&tree, "Sync");
    assert_eq!(check.properties.checked, Some(false));
    assert!(view.dispatch_semantic_action(&named(&tree, "Save").id, SemanticAction::Activate));
    assert_eq!(calls.get(), 1);
    assert!(view.dispatch_semantic_action(&check.id, SemanticAction::Activate));
    let next = draw(&mut view, form);
    assert!(checked.get_committed());
    assert_eq!(next.get(&check.id).unwrap().properties.checked, Some(true));
    assert_eq!(calls.get(), 1);
}

fn option_label(s: &String, _: usize) -> String {
    s.clone()
}

#[test]
fn combo_box_keeps_focus_on_trigger_and_exposes_active_option() {
    let value = Binding::new("Draft".to_owned());
    let form = || {
        rsx! {
            <Select::<String,String> value={value.clone()} accessible_name="Mode"
                data={vec!["Draft".into(),"Final".into()]} to_label={option_label as fn(&String,usize)->String}/>
        }
    };
    let mut view = Viewport::new();
    view.set_use_incremental_commit(true);
    let closed = draw(&mut view, form);
    let trigger = named(&closed, "Mode");
    assert_eq!(trigger.properties.expanded, Some(false));
    assert!(view.dispatch_semantic_action(&trigger.id, SemanticAction::Focus));
    let focused = draw(&mut view, form);
    assert_eq!(
        focused.get(&trigger.id).unwrap().properties.expanded,
        Some(false)
    );
    assert!(view.dispatch_semantic_action(&trigger.id, SemanticAction::Activate));
    let open = draw(&mut view, form);
    let combo = open.get(&trigger.id).unwrap();
    assert_eq!(combo.properties.expanded, Some(true));
    assert_eq!(
        combo.active_descendant.as_ref(),
        Some(&named(&open, "Draft").id)
    );
    assert_eq!(named(&open, "Draft").properties.selected, Some(true));
    let option = named(&open, "Final");
    assert!(view.dispatch_semantic_action(&option.id, SemanticAction::Activate));
    let after = draw(&mut view, form);
    assert_eq!(after.focused(), Some(&trigger.id));
    assert_eq!(
        after.get(&trigger.id).unwrap().properties.value.as_deref(),
        Some("Final")
    );
    assert!(!view.dispatch_semantic_action(&option.id, SemanticAction::Activate));
}

#[test]
fn numeric_controls_and_disclosures_have_distinct_values_and_states() {
    let mut view = Viewport::new();
    let tree = draw(&mut view, || {
        rsx! {
            <Element>
                <Slider label="Volume" value={26.0}/>
                <NumberField::<i32> label="Quantity" value={5}/>
                <Accordion title="Settings"><Button>"Hidden"</Button></Accordion>
                <TreeView::<String> nodes={vec![
                    BranchNode::new("folder","Folder").with_children(vec![
                        TreeNode::leaf("child","Child")
                    ]).into(),
                    TreeNode::leaf("last","Last")
                ]}/>
            </Element>
        }
    });
    assert_eq!(
        named(&tree, "Volume").properties.value.as_deref(),
        Some("26")
    );
    let field = named(&tree, "Quantity");
    assert_eq!(field.properties.role, AriaRole::SpinButton);
    assert_eq!(field.properties.value.as_deref(), Some("5"));
    assert_eq!(named(&tree, "Settings").properties.expanded, Some(false));
    assert!(
        tree.nodes()
            .iter()
            .all(|n| n.properties.label.as_deref() != Some("Hidden"))
    );
    assert_eq!(named(&tree, "Folder").properties.expanded, Some(false));
    assert_eq!(named(&tree, "Last").properties.expanded, None);
    assert_eq!(named(&tree, "Last").properties.role, AriaRole::TreeItem);
}

#[test]
fn range_actions_use_the_control_grid_limits_and_editable_value() {
    let volume = Binding::new(5.0);
    let quantity = Binding::new(3_i32);
    let build = || {
        rsx! {
            <Element>
                <Slider label="Volume" binding={volume.clone()} min={0.0} max={10.0} option_count={3_usize}/>
                <NumberField::<i32> label="Quantity" binding={quantity.clone()} min={2} step={2}/>
            </Element>
        }
    };
    let mut view = Viewport::new();
    view.set_use_incremental_commit(true);
    let tree = draw(&mut view, build);
    let slider = named(&tree, "Volume");
    let field = named(&tree, "Quantity");
    for _ in 0..2 {
        assert!(view.dispatch_semantic_action(&slider.id, SemanticAction::Increment));
        assert!(view.dispatch_semantic_action(&field.id, SemanticAction::Decrement));
    }
    let next = draw(&mut view, build);
    assert_eq!(volume.get_committed(), 10.0);
    assert_eq!(quantity.get_committed(), 2);
    assert_eq!(
        next.get(&field.id).unwrap().properties.value.as_deref(),
        Some("2")
    );
    assert_eq!(
        next.get(&slider.id)
            .unwrap()
            .properties
            .max_value
            .as_deref(),
        Some("10")
    );
    assert_eq!(view.focused_node_id(), None);
}

#[test]
fn disclosures_expand_and_collapse_without_picking_anything() {
    use SemanticAction::{Collapse, Expand};
    let value = Binding::new("Draft".to_owned());
    let form = || {
        rsx! {
            <Element>
                <Accordion title="Settings"><Button>"Hidden"</Button></Accordion>
                <TreeView::<String> nodes={vec![
                    BranchNode::new("folder","Folder").with_children(vec![
                        TreeNode::leaf("child","Child")
                    ]).into()
                ]}/>
                <Select::<String,String> value={value.clone()} accessible_name="Mode"
                    data={vec!["Draft".into(),"Final".into()]} to_label={option_label as fn(&String,usize)->String}/>
            </Element>
        }
    };
    let mut view = Viewport::new();
    let mut tree = draw(&mut view, form);
    for label in ["Settings", "Folder", "Mode"] {
        for (action, expanded) in [(Expand, true), (Collapse, false)] {
            let id = &named(&tree, label).id;
            assert!(view.dispatch_semantic_action(id, action), "{label}");
            tree = draw(&mut view, form);
            let node = named(&tree, label);
            assert_eq!(node.properties.expanded, Some(expanded), "{label}");
            assert!(!view.dispatch_semantic_action(&node.id, action), "{label}");
            if label == "Mode" && expanded {
                // Highlights the other option.
                assert!(view.dispatch_semantic_action(&node.id, SemanticAction::Focus));
                view.dispatch_app_key(
                    &PlatformKeyEvent {
                        key: Key::ArrowDown,
                        characters: None,
                        modifiers: Modifiers::empty(),
                        repeat: false,
                        is_composing: false,
                        timestamp: rfgui::time::Instant::now(),
                        pressed: true,
                    },
                    None,
                );
                tree = draw(&mut view, form);
            }
        }
    }
    assert_eq!(value.get_committed(), "Draft");
}
