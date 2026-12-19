//! Production component trees, keyboard routing, reconciliation and focus.
use rfgui::platform::{Key, Modifiers, PlatformKeyEvent};
use rfgui::time::Instant;
use rfgui::ui::{Binding, DispatchOutcome, NodeId, RsxNode, render_root, rsx};
use rfgui::view::{Element, Viewport};
use rfgui_components::{
    Accordion, AccordionGroup, BranchNode, Button, Checkbox, NumberField, Select, Slider,
    ToggleButton, ToggleButtonGroup, TreeNode, TreeView,
};

fn draw(v: &mut Viewport, build: impl FnOnce() -> RsxNode) {
    let tree = v.with_ui_runtime(|| render_root(build));
    v.render_rsx(&tree).unwrap();
}

fn mount(build: impl FnOnce() -> RsxNode) -> Viewport {
    let mut v = Viewport::new();
    v.set_size(480, 320);
    v.set_use_incremental_commit(true);
    draw(&mut v, build);
    v
}

fn send(v: &mut Viewport, key: Key, pressed: bool, modifiers: Modifiers) -> DispatchOutcome {
    v.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
        key,
        pressed,
        repeat: false,
        characters: None,
        is_composing: false,
        modifiers,
        timestamp: Instant::now(),
    })
}

fn down(v: &mut Viewport, key: Key) -> DispatchOutcome {
    send(v, key, true, Modifiers::empty())
}
fn tap(v: &mut Viewport, key: Key) {
    assert!(down(v, key).handled, "{key:?}");
    send(v, key, false, Modifiers::empty());
}
fn back(v: &mut Viewport) {
    assert!(send(v, Key::Tab, true, Modifiers::SHIFT).handled);
    send(v, Key::Tab, false, Modifiers::SHIFT);
}
fn focus(v: &Viewport) -> NodeId {
    v.focused_node_id().expect("focused")
}
fn children(v: &Viewport, key: NodeId) -> Vec<NodeId> {
    v.node_arena().children_of(key)
}
fn root(v: &Viewport) -> NodeId {
    v.node_arena().roots()[0]
}
fn stops(v: &Viewport) -> usize {
    v.node_arena()
        .iter()
        .filter(|(id, _)| v.node_state(*id).unwrap().tab_stop())
        .count()
}
fn label(s: &String, _: usize) -> String {
    s.clone()
}
fn skip_middle(_: &String, i: usize) -> bool {
    i == 1
}
fn select(value: &Binding<String>) -> RsxNode {
    rsx! {
        <Select::<String,String> value={value.clone()} data={vec!["A".into(),"B".into(),"C".into()]}
            to_label={label as fn(&String,usize)->String}
            to_disabled={skip_middle as fn(&String,usize)->bool}/>
    }
}
#[test]
fn select_previews_enabled_choices_then_commits_or_cancels_without_blur() {
    let value = Binding::new("A".to_owned());
    let tree = || rsx! {<Element>{select(&value)}<Button>"Next"</Button></Element>};
    let mut v = mount(tree);
    tap(&mut v, Key::Tab);
    let trigger = focus(&v);
    draw(&mut v, tree);
    assert_eq!(children(&v, trigger).len(), 1);
    tap(&mut v, Key::ArrowDown);
    draw(&mut v, tree);
    assert_eq!(children(&v, trigger).len(), 2);
    assert_eq!(value.snapshot().get(), "A");
    assert_eq!(focus(&v), trigger);
    tap(&mut v, Key::Escape);
    draw(&mut v, tree);
    assert_eq!(children(&v, trigger).len(), 1);
    assert_eq!(value.snapshot().get(), "A");
    assert_eq!(focus(&v), trigger);
    assert!(down(&mut v, Key::Escape).allows_default());
    tap(&mut v, Key::Enter);
    tap(&mut v, Key::ArrowDown);
    assert!(down(&mut v, Key::Space).handled);
    assert_eq!(value.snapshot().get(), "A");
    send(&mut v, Key::Space, false, Modifiers::empty());
    draw(&mut v, tree);
    assert_eq!(value.snapshot().get(), "C");
    assert_eq!(children(&v, trigger).len(), 1);
    tap(&mut v, Key::Home);
    tap(&mut v, Key::End);
    tap(&mut v, Key::ArrowUp);
    tap(&mut v, Key::NumberPadEnter);
    assert_eq!(value.snapshot().get(), "A");
    tap(&mut v, Key::End);
    tap(&mut v, Key::Tab);
    draw(&mut v, tree);
    assert_eq!(value.snapshot().get(), "A");
    assert_eq!(focus(&v), children(&v, root(&v))[1]);
    back(&mut v);
    assert_eq!(focus(&v), trigger);
}

#[test]
fn empty_and_fully_disabled_select_preserve_the_binding() {
    for empty in [true, false] {
        let value = Binding::new("unchanged".to_owned());
        let tree = || {
            rsx! {
                <Select::<String,String> value={value.clone()} data={if empty {Vec::<String>::new()} else {vec!["A".to_owned()]}}
                    to_label={label as fn(&String,usize)->String}
                    to_disabled={ (|_:&String,_:usize| true) as fn(&String,usize)->bool}/>
            }
        };
        let mut v = mount(tree);
        tap(&mut v, Key::Tab);
        draw(&mut v, tree);
        tap(&mut v, Key::End);
        tap(&mut v, Key::ArrowUp);
        tap(&mut v, Key::Enter);
        draw(&mut v, tree);
        assert_eq!(value.snapshot().get(), "unchanged");
        assert_eq!(focus(&v), root(&v));
        assert_eq!(children(&v, root(&v)).len(), 1);
    }
}

#[test]
fn toggle_group_remembers_one_tab_stop_and_separates_focus_from_selection() {
    let value = Binding::new(Some("C".to_owned()));
    let tree = || {
        rsx! {
            <Element>
                <Button>"Before"</Button>
                <ToggleButtonGroup value={value.clone()}>
                    <ToggleButton value="A">"A"</ToggleButton>
                    <ToggleButton value="B" disabled>"B"</ToggleButton>
                    <ToggleButton value="C">"C"</ToggleButton>
                </ToggleButtonGroup>
                <Button>"After"</Button>
            </Element>
        }
    };
    let mut v = mount(tree);
    let roots = children(&v, root(&v));
    let buttons = children(&v, roots[1]);
    let (a, c) = (buttons[0], *buttons.last().unwrap());
    assert_eq!(stops(&v), 3);
    tap(&mut v, Key::Tab);
    tap(&mut v, Key::Tab);
    assert_eq!(focus(&v), c);
    tap(&mut v, Key::ArrowRight);
    assert_eq!(focus(&v), a);
    assert!(v.node_state(a).unwrap().tab_stop());
    assert!(!v.node_state(c).unwrap().tab_stop());
    tap(&mut v, Key::ArrowRight);
    assert_eq!(focus(&v), c);
    tap(&mut v, Key::Home);
    assert_eq!(value.snapshot().get().as_deref(), Some("C"));
    tap(&mut v, Key::Tab);
    assert_eq!(focus(&v), roots[2]);
    back(&mut v);
    assert_eq!(focus(&v), a);
    tap(&mut v, Key::Space);
    draw(&mut v, tree);
    assert_eq!(value.snapshot().get().as_deref(), Some("A"));
    assert_eq!(stops(&v), 3);
    back(&mut v);
    assert_eq!(focus(&v), roots[0]);
}

#[test]
fn accordion_group_skips_disabled_headers_and_collapsed_content() {
    let expanded = Binding::new(false);
    let tree = || {
        rsx! {
            <AccordionGroup>
                <Accordion title="First" expanded_binding={expanded.clone()}>
                    <Button>"Inside"</Button>
                </Accordion>
                <Accordion title="Disabled" disabled/>
                <Accordion title="Last"/>
            </AccordionGroup>
        }
    };
    let mut v = mount(tree);
    assert_eq!(stops(&v), 1);
    tap(&mut v, Key::Tab);
    let first = focus(&v);
    tap(&mut v, Key::ArrowDown);
    let last = focus(&v);
    assert_ne!(first, last);
    tap(&mut v, Key::ArrowDown);
    assert_eq!(first, focus(&v));
    tap(&mut v, Key::Space);
    draw(&mut v, tree);
    assert!(expanded.snapshot().get());
    assert_eq!(stops(&v), 2);
    tap(&mut v, Key::Tab);
    assert!(![first, last].contains(&focus(&v)));
    assert!(down(&mut v, Key::ArrowUp).allows_default());
    back(&mut v);
    tap(&mut v, Key::Enter);
    draw(&mut v, tree);
    assert!(!expanded.snapshot().get());
    assert_eq!(stops(&v), 1);
    tap(&mut v, Key::End);
    assert_eq!(focus(&v), last);
}

#[test]
fn tree_traverses_visible_rows_and_expands_without_selecting() {
    let expanded = Binding::new(Vec::<String>::new());
    let selected = Binding::new(None::<String>);
    let tree = || {
        rsx! {
            <TreeView::<String> nodes={vec![
                BranchNode::new("folder","Folder").with_children(vec![
                    TreeNode::leaf("skip","Skip").with_disabled(true),
                    TreeNode::leaf("child","Child"),
                ]).into(),
                TreeNode::leaf("last","Last")
            ]} expanded_binding={expanded.clone()} selected_binding={selected.clone()}/>
        }
    };
    let mut v = mount(tree);
    assert_eq!(stops(&v), 1);
    tap(&mut v, Key::Tab);
    let folder = focus(&v);
    tap(&mut v, Key::ArrowRight);
    assert_eq!(expanded.snapshot().get(), ["folder"]);
    assert!(selected.snapshot().get().is_none());
    draw(&mut v, tree);
    tap(&mut v, Key::ArrowRight);
    let child = focus(&v);
    assert_eq!(child, children(&v, root(&v))[2]);
    tap(&mut v, Key::Space);
    assert_eq!(selected.snapshot().get().as_deref(), Some("child"));
    draw(&mut v, tree);
    tap(&mut v, Key::ArrowDown);
    tap(&mut v, Key::ArrowDown);
    assert_eq!(focus(&v), children(&v, root(&v))[3]);
    tap(&mut v, Key::ArrowUp);
    assert_eq!(focus(&v), child);
    tap(&mut v, Key::ArrowLeft);
    assert_eq!(focus(&v), folder);
    tap(&mut v, Key::ArrowLeft);
    draw(&mut v, tree);
    assert!(expanded.snapshot().get().is_empty());
    assert_eq!(children(&v, root(&v)).len(), 2);
    assert_eq!(stops(&v), 1);
    tap(&mut v, Key::Enter);
    assert_eq!(selected.snapshot().get().as_deref(), Some("folder"));
}

#[test]
fn modal_cross_control_navigation_respects_ime_shortcuts_and_pending_space() {
    let checked = Binding::new(false);
    let number = Binding::new(3_i32);
    let slider = Binding::new(25.);
    let value = Binding::new("A".to_owned());
    let form = |open: bool| {
        let mut roots = vec![rsx! {<Checkbox label="Opener" binding={checked.clone()}/>}];
        if open {
            roots.push(rsx! {
                <Element modal>
                    <NumberField::<i32> binding={number.clone()}/>
                    <Slider binding={slider.clone()}/>
                    {select(&value)}
                    <ToggleButtonGroup orientation="vertical">
                        <ToggleButton value="A">"A"</ToggleButton>
                        <ToggleButton value="B">"B"</ToggleButton>
                    </ToggleButtonGroup>
                </Element>
            });
        }
        RsxNode::fragment(roots)
    };
    let mut v = mount(|| form(false));
    tap(&mut v, Key::Tab);
    down(&mut v, Key::Space);
    draw(&mut v, || form(true));
    let editor = focus(&v);
    assert!(v.active_modal_node_id().is_some());
    let session = v.begin_ime_session().unwrap();
    down(&mut v, Key::ArrowUp);
    down(&mut v, Key::Tab);
    assert_eq!(focus(&v), editor);
    v.finish_ime_session(&session, String::new());
    assert_eq!(number.snapshot().get(), 3);
    tap(&mut v, Key::ArrowUp);
    assert_eq!(number.snapshot().get(), 4);
    tap(&mut v, Key::Tab);
    assert!(send(&mut v, Key::End, true, Modifiers::CTRL).allows_default());
    assert_eq!(slider.snapshot().get(), 25.);
    tap(&mut v, Key::ArrowRight);
    assert_eq!(slider.snapshot().get(), 26.);
    tap(&mut v, Key::Tab);
    let trigger = focus(&v);
    draw(&mut v, || form(true));
    let session = v.begin_ime_session().unwrap();
    down(&mut v, Key::ArrowDown);
    down(&mut v, Key::Enter);
    v.finish_ime_session(&session, String::new());
    assert_eq!(value.snapshot().get(), "A");
    tap(&mut v, Key::End);
    tap(&mut v, Key::Escape);
    assert_eq!(focus(&v), trigger);
    tap(&mut v, Key::Tab);
    let first = focus(&v);
    assert!(down(&mut v, Key::ArrowRight).allows_default());
    tap(&mut v, Key::ArrowDown);
    let second = focus(&v);
    assert_ne!(first, second);
    tap(&mut v, Key::Tab);
    assert_eq!(focus(&v), editor);
    back(&mut v);
    assert_eq!(focus(&v), second);
    draw(&mut v, || form(false));
    assert_eq!(focus(&v), root(&v));
    send(&mut v, Key::Space, false, Modifiers::empty());
    assert!(!checked.snapshot().get());
}

#[test]
fn unbound_toggle_groups_keep_separate_selections() {
    use std::{cell::RefCell, rc::Rc};
    let calls = Rc::new(RefCell::new(vec![]));
    let log = calls.clone();
    let change: rfgui_components::ToggleGroupChangeHandler =
        Rc::new(move |_, next| log.borrow_mut().push(next));
    let tree = || {
        rsx! {
            <Element>
                <ToggleButtonGroup on_change={change.clone()}>
                    <ToggleButton value="A">"First"</ToggleButton>
                </ToggleButtonGroup>
                <ToggleButtonGroup on_change={change.clone()}>
                    <ToggleButton value="A">"Second"</ToggleButton>
                </ToggleButtonGroup>
            </Element>
        }
    };
    let mut v = mount(tree);
    for _ in 0..3 {
        tap(&mut v, Key::Tab);
        tap(&mut v, Key::Enter);
        draw(&mut v, tree);
    }
    assert_eq!(
        *calls.borrow(),
        [Some("A".to_owned()), Some("A".to_owned()), None]
    );
}
