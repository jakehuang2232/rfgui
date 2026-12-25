use std::cell::{Cell, RefCell};

use super::*;
use crate::ui::{
    RsxNode, State, batch_state_updates, component, profile_ui_work, render_root, rsx,
};
use crate::view::Element;

thread_local! {
    static COMPUTED: Cell<usize> = const { Cell::new(0) };
    static SELECTED: RefCell<Option<State<Option<usize>>>> = const { RefCell::new(None) };
    static SELECT: RefCell<Option<Callback<usize>>> = const { RefCell::new(None) };
}

#[component]
fn Doubles(value: usize, unrelated: usize) -> RsxNode {
    let _ = unrelated;
    let double = use_memo(value, || {
        COMPUTED.set(COMPUTED.get() + 1);
        value * 2
    });
    RsxNode::text(double.to_string())
}

#[test]
fn a_memo_computes_again_only_for_other_deps() {
    let build = |value, unrelated| {
        let node = render_root(|| rsx! { <Doubles value={value} unrelated={unrelated} /> });
        let RsxNode::Text(text) = node else {
            panic!("unexpected node")
        };
        (text.content.clone(), COMPUTED.get())
    };
    assert_eq!(build(1, 0), ("2".into(), 1));
    assert_eq!(build(1, 1), ("2".into(), 1));
    assert_eq!(build(5, 1), ("10".into(), 2));
    // Only the last value is kept.
    assert_eq!(build(1, 1), ("2".into(), 3));
}

#[component]
fn Row(id: usize, selected: bool, select: &Callback<usize>) -> RsxNode {
    if id == 0 {
        SELECT.with(|slot| *slot.borrow_mut() = Some(select.clone()));
    }
    RsxNode::text(selected.to_string())
}

#[component]
fn List() -> RsxNode {
    let selected = use_state(|| None::<usize>);
    SELECTED.with(|slot| *slot.borrow_mut() = Some(selected.clone()));
    let current = selected.get();
    let select = use_callback((), move |id| selected.set(Some(id)));
    let rows = (0..16).map(|id| {
        rsx! { <Row key={id} id={id} selected={current == Some(id)} select={select.clone()} /> }
    });
    rsx! { <Element>{rows.collect::<Vec<_>>()}</Element> }
}

#[test]
fn rows_sharing_a_kept_callback_render_only_when_they_change() {
    let build = || profile_ui_work(|| render_root(|| rsx! { <List /> })).1;
    assert_eq!(build().component_renders, 17);
    let select = SELECT.with(|slot| slot.borrow().clone().unwrap());
    batch_state_updates(|| select.call(3));
    assert_eq!(build().component_renders, 2, "the list and row 3");
    batch_state_updates(|| select.call(7));
    assert_eq!(build().component_renders, 3, "the list and rows 3 and 7");
    let selected = SELECTED.with(|slot| slot.borrow().clone().unwrap());
    assert_eq!(selected.get(), Some(7));
}
