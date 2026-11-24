use super::{ComponentVTable, RsxNode, RsxTag, create_element, unwrap_components};
use crate::ui::{RsxKey, build_scope};
use std::cell::Cell;

thread_local! {
    static RENDER_CALLS: Cell<u32> = const { Cell::new(0) };
    static RENDER_SUM: Cell<u32> = const { Cell::new(0) };
}

#[derive(Default)]
struct TestProps {
    value: u32,
}

struct TestComp;

fn test_render(props: &TestProps, _children: Vec<RsxNode>) -> RsxNode {
    RENDER_CALLS.with(|c| c.set(c.get() + 1));
    RENDER_SUM.with(|c| c.set(c.get() + props.value));
    RsxNode::text(format!("r:{}", props.value))
}

static TEST_VTABLE: ComponentVTable<TestProps> = ComponentVTable {
    render: test_render,
    props_eq: None,
    type_name: "TestComp",
};

impl RsxTag for TestComp {
    type Props = TestProps;
    type StrictProps = TestProps;
    const ACCEPTS_CHILDREN: bool = false;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<RsxKey>,
    ) -> RsxNode {
        test_render(&props, children)
    }

    fn component_vtable() -> Option<&'static ComponentVTable<TestProps>> {
        Some(&TEST_VTABLE)
    }
}

fn make_component_node(value: u32) -> RsxNode {
    create_element::<TestComp>(TestProps { value }, Vec::new(), None)
}

#[test]
fn walker_invokes_vtable_render_on_component_node() {
    RENDER_CALLS.with(|c| c.set(0));
    RENDER_SUM.with(|c| c.set(0));
    let node = make_component_node(42);
    let out = build_scope(|| unwrap_components(node));
    RENDER_CALLS.with(|c| assert_eq!(c.get(), 1));
    RENDER_SUM.with(|c| assert_eq!(c.get(), 42));
    match out {
        RsxNode::Text(t) => assert_eq!(t.content, "r:42"),
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn walker_recurses_component_inside_element_children() {
    RENDER_CALLS.with(|c| c.set(0));
    RENDER_SUM.with(|c| c.set(0));
    // Hand-build: Element with one Component child.
    let child = make_component_node(7);
    let element = RsxNode::element("TestParent");
    let element = element.with_child(child);
    let out = build_scope(|| unwrap_components(element));
    RENDER_CALLS.with(|c| assert_eq!(c.get(), 1));
    RENDER_SUM.with(|c| assert_eq!(c.get(), 7));
    // Output root is Element; its child is the rendered Text.
    let RsxNode::Element(el) = out else {
        panic!("expected element root");
    };
    assert_eq!(el.children.len(), 1);
    match &el.children[0] {
        RsxNode::Text(t) => assert_eq!(t.content, "r:7"),
        other => panic!("expected text child, got {other:?}"),
    }
}

#[test]
fn walker_unconstructed_component_drops_props() {
    // Node is dropped without walking — Drop must free the boxed props
    // exactly once.
    let node = make_component_node(99);
    drop(node);
    // No assertion beyond "this does not leak or double-free"; Miri
    // would catch either. Dropping does not render.
}
