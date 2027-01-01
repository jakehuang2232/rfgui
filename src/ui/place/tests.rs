use crate::ui::{GlobalKey, RsxNode, State, component, render_root, rsx, use_state};
use crate::view::Element;
use std::cell::{Cell, RefCell};

thread_local! {
    static MOUNTED: Cell<u32> = const { Cell::new(0) };
    static CARD: RefCell<Option<State<bool>>> = const { RefCell::new(None) };
}

/// Shows its name and the number that its state got on mount.
#[component]
fn Counter(name: char) -> RsxNode {
    let id = use_state(|| {
        MOUNTED.set(MOUNTED.get() + 1);
        MOUNTED.get()
    });
    RsxNode::text(format!("{name}{} ", id.get()))
}

/// Puts its children somewhere of its own, and can render again without them
/// being new.
#[component]
fn Card(children: Vec<RsxNode>) -> RsxNode {
    let open = use_state(|| false);
    CARD.set(Some(open.clone()));
    let extra = open.get().then(|| rsx! { <Counter name={'x'} /> });
    rsx! { <Element>{extra}<Element>{children}</Element></Element> }
}

fn text(node: &RsxNode) -> String {
    match node {
        RsxNode::Text(node) => node.content.clone(),
        other => other.children().unwrap().iter().map(text).collect(),
    }
}

/// What `page` shows, first with `false`, then `true`, then `false` again.
fn shown(page: fn(bool) -> RsxNode) -> [String; 3] {
    MOUNTED.set(0);
    let out = [false, true, false].map(|on| {
        let shown = text(&render_root(|| page(on)));
        shown.split_whitespace().collect::<Vec<_>>().join(" ")
    });
    // State goes when a build renders other components.
    render_root(|| rsx! { <Card /> });
    out
}

fn counter(name: char) -> RsxNode {
    rsx! { <Counter name={name} /> }
}

#[test]
fn what_comes_and_goes_before_a_component_leaves_its_state_alone() {
    let pages: [fn(bool) -> RsxNode; 6] = [
        |on| {
            let a = on.then(|| counter('a'));
            rsx! { <Element>{a}<Counter name={'b'} /></Element> }
        },
        |on| {
            let a = on.then(|| counter('a'));
            rsx! { <Element><Element>{a}</Element><Counter name={'b'} /></Element> }
        },
        |on| {
            let a = on.then(|| rsx! { <Counter key={1} name={'a'} /> });
            rsx! {
                <Element><Element>{a}</Element><Element><Counter name={'b'} /></Element></Element>
            }
        },
        |on| {
            let a = on.then(|| rsx! { <Element>{counter('a')}</Element> });
            rsx! { <Element>{a}<Element><Counter name={'b'} /></Element></Element> }
        },
        |on| {
            let a = on.then(|| counter('a'));
            rsx! { <Card>{a}<Counter name={'b'} /></Card> }
        },
        |on| {
            let a = on.then(|| counter('a'));
            rsx! { {a.into_iter().collect::<Vec<_>>()} <Counter name={'b'} /> }
        },
    ];
    for (index, page) in pages.into_iter().enumerate() {
        assert_eq!(shown(page), ["b1", "a2 b1", "b1"], "page {index}");
    }
    // One or the other, in the same place.
    let shown = shown(|on| {
        let a = if on {
            counter('a')
        } else {
            rsx! { <Element>"-"</Element> }
        };
        rsx! { <Element>{a}<Counter name={'b'} /></Element> }
    });
    assert_eq!(shown, ["-b1", "a2 b1", "-b1"]);
}

#[test]
fn a_key_counts_where_it_is() {
    // The same keys in two lists.
    let lists = shown(|_| {
        let list = |name| vec![rsx! { <Counter key={1} name={name} /> }];
        rsx! { <Element>{list('a')}{list('b')}<Element>{list('c')}</Element></Element> }
    });
    assert_eq!(lists, ["a1 b2 c3"; 3]);
    // On the element around a component.
    let rows = shown(|on| {
        let names = if on { "bc" } else { "abc" };
        let rows = names.chars().map(|name| {
            rsx! { <Element key={name}><Counter name={name} /></Element> }
        });
        rsx! { <Element>{rows.collect::<Vec<_>>()}</Element> }
    });
    assert_eq!(rows, ["a1 b2 c3", "b2 c3", "a4 b2 c3"]);
}

#[test]
fn only_a_global_key_takes_state_to_another_element() {
    fn page(on: bool, moving: RsxNode) -> RsxNode {
        let (a, b) = if on {
            (None, Some(moving))
        } else {
            (Some(moving), None)
        };
        rsx! { <Element><Element>{a}</Element><Element>{b}</Element></Element> }
    }
    let local = shown(|on| page(on, rsx! { <Counter key={1} name={'a'} /> }));
    assert_eq!(local, ["a1", "a2", "a3"]);
    let global = shown(|on| {
        page(
            on,
            rsx! { <Counter key={GlobalKey::from("moving")} name={'a'} /> },
        )
    });
    assert_eq!(global, ["a1"; 3]);
    let inside = shown(|on| {
        page(
            on,
            rsx! { <Element key={GlobalKey::from("around")}><Counter name={'a'} /></Element> },
        )
    });
    assert_eq!(inside, ["a1"; 3]);
}

#[test]
fn children_keep_their_state_when_only_the_component_around_them_renders_again() {
    MOUNTED.set(0);
    // Not new on every render, so that `Card` gets the same children.
    #[component]
    fn Page() -> RsxNode {
        rsx! { <Card><Counter name={'a'} /><Element><Counter name={'b'} /></Element></Card> }
    }
    let show = || text(&render_root(|| rsx! { <Page /> }));
    assert_eq!(show(), "a1 b2 ");
    CARD.with_borrow(|card| card.clone()).unwrap().set(true);
    assert_eq!(show(), "x3 a1 b2 ");
}
