//! Sizes a flex container gives its children, on both axes.

use crate::style::{CrossSize, Flex, Layout, Length, ScrollDirection, flex};
use crate::ui::{RsxNode, rsx};
use crate::view::Element as HostElement;
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::test_support::{child_key, commit_rsx_tree, nth_child_snapshot};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Axis {
    Width,
    Height,
}

/// A box of `main` along the axis; `None` leaves it to the content.
fn along(axis: Axis, main: Option<Length>, flex: Flex, scrolls: bool, content: RsxNode) -> RsxNode {
    let other = Some(Length::px(10.0));
    let (width, height, direction) = match axis {
        Axis::Width => (main, other, ScrollDirection::Horizontal),
        Axis::Height => (other, main, ScrollDirection::Vertical),
    };
    let direction = if scrolls {
        direction
    } else {
        ScrollDirection::None
    };
    rsx! {
        <HostElement style={{ width: width, height: height, flex: flex, layout: line(axis), scroll_direction: direction }}>
            {content}
        </HostElement>
    }
}

fn line(axis: Axis) -> Layout {
    match axis {
        Axis::Width => Layout::flex().row().into(),
        Axis::Height => Layout::flex().column().into(),
    }
}

fn block(axis: Axis, main: Length) -> RsxNode {
    along(
        axis,
        Some(main),
        flex().shrink(0.0),
        false,
        RsxNode::fragment(vec![]),
    )
}

fn commit(tree: &RsxNode) -> (NodeArena, NodeKey) {
    let mut arena = NodeArena::new();
    let root = commit_rsx_tree(&mut arena, tree)[0];
    let mut viewport = crate::view::viewport::Viewport::new();
    // The second pass measures with what the first one assigned.
    for _ in 0..2 {
        crate::view::viewport::layout_artifact_style_scene_for_test(
            &mut viewport,
            &mut arena,
            root,
            [800.0, 600.0],
        );
    }
    (arena, root)
}

/// The extents along `axis` of a 40 px header and `item` after it in 200 px,
/// then that of the item's first child.
fn beside_header(axis: Axis, item: RsxNode) -> [f32; 3] {
    let header = along(
        axis,
        Some(Length::px(40.0)),
        flex(),
        false,
        RsxNode::fragment(vec![]),
    );
    let (arena, root) = commit(&along(
        axis,
        Some(Length::px(200.0)),
        flex(),
        false,
        RsxNode::fragment(vec![header, item]),
    ));
    let extent = |parent, index| {
        let child = nth_child_snapshot(&arena, parent, index);
        match axis {
            Axis::Width => child.width,
            Axis::Height => child.height,
        }
    };
    [
        extent(root, 0),
        extent(root, 1),
        extent(child_key(&arena, root, 1), 0),
    ]
}

#[test]
fn a_flexed_size_is_what_percentages_below_refer_to() {
    for axis in [Axis::Width, Axis::Height] {
        let half = || block(axis, Length::percent(50.0));
        let grown = along(axis, None, flex().grow(1.0), false, half());
        assert_eq!(beside_header(axis, grown), [40.0, 160.0, 80.0], "{axis:?}");
        // Only the item can shrink.
        let shrunk = along(axis, Some(Length::px(300.0)), flex(), false, half());
        let [header, item, half] = beside_header(axis, shrunk);
        assert!((header + item - 200.0).abs() < 0.01, "{axis:?}");
        assert!((half - item * 0.5).abs() < 0.01, "{axis:?}");
    }
}

#[test]
fn a_scrolling_item_takes_the_space_the_others_leave() {
    for axis in [Axis::Width, Axis::Height] {
        for (content, scroller) in [(900.0, 160.0), (60.0, 60.0)] {
            let item = along(axis, None, flex(), true, block(axis, Length::px(content)));
            assert_eq!(
                beside_header(axis, item),
                [40.0, scroller, content],
                "{axis:?}"
            );
        }
    }
}

#[test]
fn nested_containers_fit_into_the_space_the_others_leave() {
    for axis in [Axis::Width, Axis::Height] {
        let fill = along(
            axis,
            None,
            flex().grow(1.0),
            false,
            RsxNode::fragment(vec![]),
        );
        let scroller = along(axis, None, flex(), true, block(axis, Length::px(900.0)));
        for inner in [fill, scroller] {
            let item = along(axis, None, flex(), false, inner);
            assert_eq!(beside_header(axis, item), [40.0, 160.0, 160.0], "{axis:?}");
        }
    }
}

#[test]
fn a_scrolling_item_makes_room_for_content_that_does_not_shrink() {
    for axis in [Axis::Width, Axis::Height] {
        let rigid = along(axis, None, flex(), false, block(axis, Length::px(150.0)));
        let scroller = along(axis, None, flex(), true, block(axis, Length::px(90.0)));
        let (arena, root) = commit(&along(
            axis,
            Some(Length::px(200.0)),
            flex(),
            false,
            RsxNode::fragment(vec![rigid, scroller]),
        ));
        let sizes = [0, 1].map(|index| {
            let child = nth_child_snapshot(&arena, root, index);
            match axis {
                Axis::Width => child.width,
                Axis::Height => child.height,
            }
        });
        assert_eq!(sizes, [150.0, 50.0], "{axis:?}");
    }
}

#[test]
fn a_stretched_height_is_what_percentages_below_refer_to() {
    let (arena, root) = commit(&rsx! {
        <HostElement style={{ layout: Layout::flex().row().cross_size(CrossSize::Stretch) }}>
            <HostElement style={{ width: Length::px(20.0) }}>
                <HostElement style={{ width: Length::px(10.0), height: Length::percent(100.0) }} />
            </HostElement>
            <HostElement style={{ width: Length::px(20.0), height: Length::px(60.0) }} />
        </HostElement>
    });
    let item = child_key(&arena, root, 0);
    assert_eq!(nth_child_snapshot(&arena, root, 0).height, 60.0);
    assert_eq!(nth_child_snapshot(&arena, item, 0).height, 60.0);
}

#[test]
fn a_percentage_of_nothing_known_leaves_the_size_to_the_content() {
    for layout in [Layout::flow().column(), Layout::flow().row()] {
        let (arena, root) = commit(&rsx! {
            <HostElement style={{ width: Length::px(200.0), layout: layout }}>
                <HostElement style={{ width: Length::px(50.0), height: Length::percent(100.0) }}>
                    <HostElement style={{ width: Length::px(10.0), height: Length::px(30.0) }} />
                </HostElement>
            </HostElement>
        });
        assert_eq!(nth_child_snapshot(&arena, root, 0).height, 30.0);
    }
}
