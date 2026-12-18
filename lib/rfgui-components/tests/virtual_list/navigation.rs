use super::*;
use rfgui::platform::{Key, Modifiers, PlatformKeyEvent};
use rfgui::ui::{AriaRole, Binding};
use rfgui::view::{SemanticNode, SemanticTree};
use rfgui_components::DynamicVirtualList;

fn press(view: &mut Viewport, key: Key) -> bool {
    let event = PlatformKeyEvent {
        key,
        characters: None,
        modifiers: Modifiers::empty(),
        repeat: false,
        is_composing: false,
        pressed: true,
        timestamp: rfgui::time::Instant::now(),
    };
    let result = view.dispatch_platform_key_event_outcome(&event).handled;
    view.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
        pressed: false,
        ..event
    });
    result
}

fn focused(tree: &SemanticTree) -> &SemanticNode {
    tree.nodes()
        .iter()
        .find(|n| n.focused)
        .expect("missing focus owner")
}

fn active(tree: &SemanticTree) -> &SemanticNode {
    tree.get(
        focused(tree)
            .active_descendant
            .as_ref()
            .expect("missing mounted active row"),
    )
    .unwrap()
}

struct RowsApp(bool);
impl App for RowsApp {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let dynamic = self.0;
        let row: VirtualRowBuilder = Rc::new(move |i| {
            let h = if dynamic && i % 2 == 1 { 30. } else { 20. };
            rsx! {<Element style={{width:Length::px(100.),height:Length::px(h)}}/>}
        });
        if dynamic {
            rsx! {<DynamicVirtualList item_count={100_000} height={100.} estimated_row_height={20.} render_row={row}/>}
        } else {
            rsx! {<VirtualList item_count={100_000} height={100.} row_height={20.} render_row={row}/>}
        }
    }
}

#[test]
fn keyboard_reveals_unmounted_rows_and_keeps_owner_focus() {
    for dynamic in [false, true] {
        let mut v = Viewport::new();
        v.set_size(160, 100);
        v.set_app(Box::new(RowsApp(dynamic)));
        frame(&mut v);
        assert!(press(&mut v, Key::Tab));
        frame(&mut v);
        let root = v
            .node_arena()
            .get(v.focused_node_id().unwrap())
            .unwrap()
            .element
            .stable_id();
        for (key, position) in [
            (Key::End, 100_000),
            (Key::ArrowUp, 99_999),
            (Key::Home, 1),
            (Key::PageDown, 6),
            (Key::PageUp, 1),
        ] {
            assert!(press(&mut v, key));
            frame(&mut v);
            let tree = v.semantic_tree();
            assert_eq!(focused(&tree).properties.role, AriaRole::List);
            let row = active(&tree);
            assert_eq!(row.properties.position_in_set, Some(position));
            assert_eq!(row.properties.set_size, Some(100_000));
            assert!(
                row.bounds.y >= -0.01 && row.bounds.y + row.bounds.height <= 100.01,
                "{dynamic} {key:?}: {:?}",
                row.bounds
            );
            let owner = v.focused_node_id().unwrap();
            assert_eq!(v.node_arena().get(owner).unwrap().element.stable_id(), root);
            assert!(v.node_arena().len() < 36);
            assert_eq!(frame(&mut v).component_renders, 0, "idle after {key:?}");
        }
        scroll(&v, 400_000.);
        frame(&mut v);
        assert!(focused(&v.semantic_tree()).active_descendant.is_none());
        assert!(press(&mut v, Key::Home));
        frame(&mut v);
        assert_eq!(
            active(&v.semantic_tree()).properties.position_in_set,
            Some(1)
        );
        assert!(press(&mut v, Key::End));
        frame(&mut v);
        scroll(&v, 0.);
        frame(&mut v);
        assert!(focused(&v.semantic_tree()).active_descendant.is_none());
        v.set_focused_node_id(None);
        frame(&mut v);
        scroll(&v, 0.);
        frame(&mut v);
        let key = v.node_arena().roots()[0];
        v.set_focused_node_id(Some(key));
        frame(&mut v);
        assert_eq!(
            active(&v.semantic_tree()).properties.position_in_set,
            Some(100_000)
        );
    }
}

struct Menu(Binding<usize>);
impl App for Menu {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        use rfgui_components::Select;
        fn label(i: &usize, _: usize) -> String {
            format!("Entry {i}")
        }
        fn value(i: &usize, _: usize) -> usize {
            *i
        }
        fn disabled(i: &usize, _: usize) -> bool {
            *i == 99_999
        }
        rsx! {<Select::<usize,usize> data={(0..100_000).collect::<Vec<_>>()} value={self.0.clone()}
        to_label={label as fn(&usize,usize)->String}
        to_value={value as fn(&usize,usize)->usize}
        to_disabled={disabled as fn(&usize,usize)->bool}/>}
    }
}

#[test]
fn select_jumps_over_disabled_options_and_commits_only_on_activation() {
    let mut v = Viewport::new();
    v.set_size(360, 320);
    let selected = Binding::new(50_000);
    v.set_app(Box::new(Menu(selected.clone())));
    frame(&mut v);
    assert!(press(&mut v, Key::Tab));
    frame(&mut v);
    assert_eq!(focused(&v.semantic_tree()).properties.expanded, Some(false));
    assert!(press(&mut v, Key::Enter));
    frame(&mut v);
    for (key, position) in [
        (None, 50_001),
        (Some(Key::Home), 1),
        (Some(Key::End), 99_999),
    ] {
        if let Some(key) = key {
            assert!(press(&mut v, key));
            frame(&mut v);
        }
        let tree = v.semantic_tree();
        assert_eq!(focused(&tree).properties.role, AriaRole::ComboBox);
        let option = active(&tree);
        assert_eq!(option.properties.position_in_set, Some(position));
        assert_eq!(option.properties.set_size, Some(100_000));
        let menu = tree
            .nodes()
            .iter()
            .find(|n| n.properties.role == AriaRole::ListBox)
            .unwrap();
        assert!(
            option.bounds.y >= menu.bounds.y
                && option.bounds.y + option.bounds.height
                    <= menu.bounds.y + menu.bounds.height + 0.1,
            "{key:?} {:?} {:?}",
            option.bounds,
            menu.bounds
        );
        assert_eq!(selected.snapshot().get(), 50_000);
        assert!(v.node_arena().len() < 100);
    }
    assert!(press(&mut v, Key::Enter));
    frame(&mut v);
    assert_eq!(selected.snapshot().get(), 99_998);
    assert_eq!(focused(&v.semantic_tree()).properties.expanded, Some(false));
}

struct Tree {
    selected: Binding<Option<usize>>,
    expanded: Binding<Vec<usize>>,
}

impl App for Tree {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        use rfgui_components::{BranchNode, TreeNode, TreeView};
        let mut nodes: Vec<TreeNode<usize>> = (0usize..9999)
            .map(|i| TreeNode::leaf(i, format!("Leaf {i}")))
            .collect();
        nodes.push(
            BranchNode::new(9999usize, "Last branch")
                .with_children(vec![
                    TreeNode::leaf(10000usize, "Disabled").with_disabled(true),
                    TreeNode::leaf(10001usize, "Child"),
                ])
                .into(),
        );
        rsx! {<TreeView::<usize> nodes={nodes} virtual_height={112.} selected_binding={self.selected.clone()} expanded_binding={self.expanded.clone()}/>}
    }
}

#[test]
fn virtual_tree_navigates_beyond_mounted_rows_and_preserves_selection_on_collapse() {
    let mut v = Viewport::new();
    v.set_size(320, 112);
    let selected = Binding::new(None);
    let expanded = Binding::new(vec![]);
    v.set_app(Box::new(Tree {
        selected: selected.clone(),
        expanded: expanded.clone(),
    }));
    frame(&mut v);
    for (key, label) in [
        (Key::Tab, "Leaf 0"),
        (Key::End, "Last branch"),
        (Key::ArrowRight, "Last branch"),
        (Key::ArrowRight, "Child"),
        (Key::Enter, "Child"),
        (Key::ArrowLeft, "Last branch"),
        (Key::ArrowLeft, "Last branch"),
    ] {
        assert!(press(&mut v, key), "{key:?}");
        frame(&mut v);
        let tree = v.semantic_tree();
        let item = active(&tree);
        assert_eq!(item.properties.label.as_deref(), Some(label), "{key:?}");
        assert!(
            item.bounds.y >= 0. && item.bounds.y + item.bounds.height <= 112.1,
            "{key:?} {:?}",
            item.bounds
        );
        if label == "Child" {
            assert_eq!(item.properties.level, Some(2));
            assert_eq!(item.properties.position_in_set, Some(2));
            assert_eq!(item.properties.set_size, Some(2));
            assert_eq!(expanded.snapshot().get(), vec![9999]);
        }
        assert!(v.node_arena().len() < 120);
    }
    assert!(expanded.snapshot().get().is_empty());
    assert_eq!(selected.snapshot().get(), Some(10001));
    assert_eq!(active(&v.semantic_tree()).properties.expanded, Some(false));
    assert!(press(&mut v, Key::ArrowRight));
    frame(&mut v);
    let tree = v.semantic_tree();
    assert!(
        tree.nodes()
            .iter()
            .any(|n| n.properties.label.as_deref() == Some("Child")
                && n.properties.selected == Some(true))
    );
}

fn click_row(v: &mut Viewport, item: &SemanticNode) {
    use rfgui::view::viewport::PointerButton::Left;
    v.set_pointer_position_viewport(item.bounds.x + 12., item.bounds.y + item.bounds.height / 2.);
    v.dispatch_pointer_move_event();
    v.set_pointer_button_pressed(Left, true);
    v.dispatch_pointer_down_event(Left);
    v.set_pointer_button_pressed(Left, false);
    v.dispatch_pointer_up_event(Left);
    v.dispatch_click_event(Left);
    frame(v);
}

#[test]
fn pointer_selects_the_logical_record_after_a_keyboard_jump() {
    let mut view = Viewport::new();
    view.set_size(360, 320);
    let selected = Binding::new(0);
    view.set_app(Box::new(Menu(selected.clone())));
    frame(&mut view);
    assert!(press(&mut view, Key::Tab));
    frame(&mut view);
    assert!(press(&mut view, Key::End));
    frame(&mut view);
    let tree = view.semantic_tree();
    let row = tree
        .nodes()
        .iter()
        .find(|n| n.properties.position_in_set == Some(99_998))
        .unwrap();
    click_row(&mut view, row);
    assert_eq!(selected.snapshot().get(), 99_997);
    assert_eq!(
        focused(&view.semantic_tree()).properties.expanded,
        Some(false)
    );

    let mut view = Viewport::new();
    view.set_size(320, 112);
    let selected = Binding::new(None);
    let expanded = Binding::new(vec![]);
    view.set_app(Box::new(Tree {
        selected: selected.clone(),
        expanded: expanded.clone(),
    }));
    frame(&mut view);
    assert!(press(&mut view, Key::Tab));
    frame(&mut view);
    assert!(press(&mut view, Key::End));
    frame(&mut view);
    let tree = view.semantic_tree();
    click_row(&mut view, active(&tree));
    assert_eq!(selected.snapshot().get(), Some(9999));
    assert_eq!(expanded.snapshot().get(), vec![9999]);
    assert_eq!(
        focused(&view.semantic_tree()).properties.role,
        AriaRole::Tree
    );
}
