//! Trees with nested scroll containers.

use super::*;
use crate::view::base_component::{DirtyPassMask, Size};

fn install_geometry(arena: &NodeArena, key: NodeKey, rect: Rect, content: Size) {
    let mut element = crate::view::test_support::get_element_mut::<Element>(arena, key);
    element.layout_state.layout_position.x = rect.x;
    element.layout_state.layout_position.y = rect.y;
    element.layout_state.layout_size = Size {
        width: rect.width,
        height: rect.height,
    };
    element.layout_state.layout_inner_position.x = rect.x;
    element.layout_state.layout_inner_position.y = rect.y;
    element.layout_state.layout_inner_size = Size {
        width: rect.width,
        height: rect.height,
    };
    element.layout_state.content_size = content;
    element.set_background_color_value(Color::rgb(24, 48, 72));
    element.clear_local_dirty_flags(DirtyPassMask::LAYOUT.union(DirtyPassMask::PLACEMENT));
}

pub(crate) fn nested_scroll_plan_fixture() -> (
    NodeArena,
    NodeKey,
    NodeKey,
    NodeKey,
    PropertyTrees,
    PaintGenerationTracker,
) {
    let mut arena = NodeArena::new();
    let outer = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x1251_00, 10.0, 20.0, 100.0, 80.0,
    ))));
    let inner = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x1251_01, 10.0, 20.0, 100.0, 300.0,
    ))));
    let leaf = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x1251_02, 10.0, 20.0, 100.0, 600.0,
    ))));
    arena.set_parent(inner, Some(outer));
    arena.push_child(outer, inner);
    arena.set_parent(leaf, Some(inner));
    arena.push_child(inner, leaf);
    for owner in [outer, inner] {
        let mut style = Style::new();
        style.insert(
            PropertyId::ScrollDirection,
            ParsedValue::ScrollDirection(ScrollDirection::Vertical),
        );
        style.insert(
            PropertyId::Layout,
            ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
        );
        crate::view::test_support::get_element_mut::<Element>(&arena, owner).apply_style(style);
    }
    install_geometry(
        &arena,
        outer,
        Rect {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 80.0,
        },
        Size {
            width: 100.0,
            height: 300.0,
        },
    );
    install_geometry(
        &arena,
        inner,
        Rect {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 300.0,
        },
        Size {
            width: 100.0,
            height: 600.0,
        },
    );
    install_geometry(
        &arena,
        leaf,
        Rect {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 600.0,
        },
        Size {
            width: 100.0,
            height: 600.0,
        },
    );
    arena.refresh_subtree_dirty_cache(outer);
    let mut properties = PropertyTrees::default();
    properties.sync(&arena, &[outer]);
    assert!(properties.validation_errors.is_empty());
    let mut generations = PaintGenerationTracker::default();
    generations.sync(&arena, &[outer], &properties);
    (arena, outer, inner, leaf, properties, generations)
}

pub(crate) fn native_scroll_forest_plan_fixture() -> (
    NodeArena,
    Vec<NodeKey>,
    PropertyTrees,
    PaintGenerationTracker,
) {
    fn attach(arena: &mut NodeArena, parent: NodeKey, child: NodeKey) {
        arena.set_parent(child, Some(parent));
        arena.push_child(parent, child);
    }
    fn scroll_style(axis: ScrollDirection) -> Style {
        let mut style = Style::new();
        style.insert(
            PropertyId::ScrollDirection,
            ParsedValue::ScrollDirection(axis),
        );
        style.insert(
            PropertyId::Layout,
            ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
        );
        style
    }
    fn neutral_style() -> Style {
        let mut style = Style::new();
        style.insert(
            PropertyId::Layout,
            ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
        );
        style
    }

    let mut arena = NodeArena::new();
    let root0 = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_00, 0.0, 0.0, 700.0, 700.0,
    ))));
    let s0 = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_01, 10.0, 20.0, 100.0, 80.0,
    ))));
    let wrapper0 = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_02, 10.0, 20.0, 100.0, 300.0,
    ))));
    let s1 = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_03, 10.0, 20.0, 100.0, 300.0,
    ))));
    let wrapper1 = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_04, 10.0, 20.0, 300.0, 300.0,
    ))));
    let s2 = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_05, 10.0, 20.0, 300.0, 300.0,
    ))));
    let leaf0 = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_06, 10.0, 20.0, 600.0, 600.0,
    ))));
    let between = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_07, 330.0, 20.0, 20.0, 20.0,
    ))));
    let s2b = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_08, 400.0, 20.0, 100.0, 100.0,
    ))));
    let leaf0b = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_09, 390.0, 10.0, 200.0, 200.0,
    ))));
    attach(&mut arena, root0, s0);
    attach(&mut arena, s0, wrapper0);
    attach(&mut arena, wrapper0, s1);
    attach(&mut arena, s1, wrapper1);
    attach(&mut arena, wrapper1, s2);
    attach(&mut arena, s2, leaf0);
    attach(&mut arena, wrapper1, between);
    attach(&mut arena, wrapper1, s2b);
    attach(&mut arena, s2b, leaf0b);

    let root1 = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_10, 0.0, 0.0, 400.0, 220.0,
    ))));
    let s3 = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_11, 0.0, 0.0, 80.0, 80.0,
    ))));
    let leaf1 = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_12, 0.0, 0.0, 160.0, 80.0,
    ))));
    let s4 = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_13, 200.0, 0.0, 80.0, 80.0,
    ))));
    let leaf2 = arena.insert(Node::new(Box::new(Element::new_with_id(
        0x12f0_14, 200.0, 0.0, 160.0, 160.0,
    ))));
    attach(&mut arena, root1, s3);
    attach(&mut arena, s3, leaf1);
    attach(&mut arena, root1, s4);
    attach(&mut arena, s4, leaf2);

    for wrapper in [root0, wrapper0, wrapper1, root1] {
        crate::view::test_support::get_element_mut::<Element>(&arena, wrapper)
            .apply_style(neutral_style());
    }

    crate::view::test_support::get_element_mut::<Element>(&arena, s0)
        .apply_style(scroll_style(ScrollDirection::Vertical));
    let mut rounded_horizontal = scroll_style(ScrollDirection::Horizontal);
    rounded_horizontal.insert(
        PropertyId::BorderRadius,
        ParsedValue::Length(crate::style::Length::px(8.0)),
    );
    crate::view::test_support::get_element_mut::<Element>(&arena, s1)
        .apply_style(rounded_horizontal);
    crate::view::test_support::get_element_mut::<Element>(&arena, s2)
        .apply_style(scroll_style(ScrollDirection::Both));
    crate::view::test_support::get_element_mut::<Element>(&arena, s3)
        .apply_style(scroll_style(ScrollDirection::Horizontal));
    crate::view::test_support::get_element_mut::<Element>(&arena, s4)
        .apply_style(scroll_style(ScrollDirection::Both));
    crate::view::test_support::get_element_mut::<Element>(&arena, s2b)
        .apply_style(scroll_style(ScrollDirection::Both));
    crate::view::test_support::get_element_mut::<Element>(&arena, s0)
        .restore_scroll_offset((0.0, 24.0));
    crate::view::test_support::get_element_mut::<Element>(&arena, s1)
        .restore_scroll_offset((40.0, 0.0));
    crate::view::test_support::get_element_mut::<Element>(&arena, s2)
        .restore_scroll_offset((30.0, 50.0));
    crate::view::test_support::get_element_mut::<Element>(&arena, s3)
        .restore_scroll_offset((20.0, 0.0));
    crate::view::test_support::get_element_mut::<Element>(&arena, s4)
        .restore_scroll_offset((20.0, 30.0));
    crate::view::test_support::get_element_mut::<Element>(&arena, s2b)
        .restore_scroll_offset((10.0, 10.0));

    install_geometry(
        &arena,
        root0,
        Rect {
            x: 0.0,
            y: 0.0,
            width: 700.0,
            height: 700.0,
        },
        Size {
            width: 700.0,
            height: 700.0,
        },
    );
    install_geometry(
        &arena,
        s0,
        Rect {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 80.0,
        },
        Size {
            width: 100.0,
            height: 300.0,
        },
    );
    install_geometry(
        &arena,
        wrapper0,
        Rect {
            x: 10.0,
            y: -4.0,
            width: 100.0,
            height: 300.0,
        },
        Size {
            width: 100.0,
            height: 300.0,
        },
    );
    install_geometry(
        &arena,
        s1,
        Rect {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 300.0,
        },
        Size {
            width: 300.0,
            height: 300.0,
        },
    );
    install_geometry(
        &arena,
        wrapper1,
        Rect {
            x: -30.0,
            y: 20.0,
            width: 300.0,
            height: 300.0,
        },
        Size {
            width: 300.0,
            height: 300.0,
        },
    );
    install_geometry(
        &arena,
        s2,
        Rect {
            x: 10.0,
            y: 20.0,
            width: 300.0,
            height: 300.0,
        },
        Size {
            width: 600.0,
            height: 600.0,
        },
    );
    install_geometry(
        &arena,
        leaf0,
        Rect {
            x: -20.0,
            y: -30.0,
            width: 600.0,
            height: 600.0,
        },
        Size {
            width: 600.0,
            height: 600.0,
        },
    );
    install_geometry(
        &arena,
        between,
        Rect {
            x: 330.0,
            y: 20.0,
            width: 20.0,
            height: 20.0,
        },
        Size {
            width: 20.0,
            height: 20.0,
        },
    );
    install_geometry(
        &arena,
        s2b,
        Rect {
            x: 400.0,
            y: 20.0,
            width: 100.0,
            height: 100.0,
        },
        Size {
            width: 200.0,
            height: 200.0,
        },
    );
    install_geometry(
        &arena,
        leaf0b,
        Rect {
            x: 390.0,
            y: 10.0,
            width: 200.0,
            height: 200.0,
        },
        Size {
            width: 200.0,
            height: 200.0,
        },
    );
    for (key, rect, content) in [
        (
            root1,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 400.0,
                height: 220.0,
            },
            Size {
                width: 400.0,
                height: 220.0,
            },
        ),
        (
            s3,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 80.0,
                height: 80.0,
            },
            Size {
                width: 160.0,
                height: 80.0,
            },
        ),
        (
            leaf1,
            Rect {
                x: -20.0,
                y: 0.0,
                width: 160.0,
                height: 80.0,
            },
            Size {
                width: 160.0,
                height: 80.0,
            },
        ),
        (
            s4,
            Rect {
                x: 200.0,
                y: 0.0,
                width: 80.0,
                height: 80.0,
            },
            Size {
                width: 160.0,
                height: 160.0,
            },
        ),
        (
            leaf2,
            Rect {
                x: 180.0,
                y: -30.0,
                width: 160.0,
                height: 160.0,
            },
            Size {
                width: 160.0,
                height: 160.0,
            },
        ),
    ] {
        install_geometry(&arena, key, rect, content);
    }
    for root in [root0, root1] {
        arena.refresh_subtree_dirty_cache(root);
    }
    let roots = vec![root0, root1];
    let mut properties = PropertyTrees::default();
    properties.sync(&arena, &roots);
    assert!(properties.validation_errors.is_empty());
    let mut generations = PaintGenerationTracker::default();
    generations.sync(&arena, &roots, &properties);
    for boundary in [s0, s1, s2, s2b, s3, s4] {
        let element = crate::view::test_support::get_element::<Element>(&arena, boundary);
        assert!(
            matches!(
                element.scroll_geometry_observation(boundary, &arena),
                crate::view::base_component::ScrollGeometryObservation::Exact(_)
            ),
            "fixture must supply live scroll geometry {boundary:?}"
        );
    }
    (arena, roots, properties, generations)
}
