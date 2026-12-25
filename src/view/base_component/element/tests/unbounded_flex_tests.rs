//! Flex containers inside of a scroll container, which offers no bound to
//! grow into.

use crate::style::{Layout, Length, Padding, ScrollDirection, flex};
use crate::ui::{RsxNode, rsx};
use crate::view::Element as HostElement;
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::test_support::{child_key, commit_rsx_tree, nth_child_snapshot};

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

fn sizes(arena: &NodeArena, parent: NodeKey, count: usize) -> Vec<(f32, f32)> {
    (0..count)
        .map(|index| {
            let child = nth_child_snapshot(arena, parent, index);
            (child.width, child.height)
        })
        .collect()
}

fn block(width: f32, height: f32) -> RsxNode {
    rsx! { <HostElement style={{ width: Length::px(width), height: Length::px(height) }} /> }
}

fn scroller(direction: ScrollDirection, content: RsxNode) -> RsxNode {
    rsx! {
        <HostElement style={{
            width: Length::px(200.0),
            height: Length::px(100.0),
            layout: Layout::flow().column().no_wrap(),
            scroll_direction: direction,
        }}>
            {content}
        </HostElement>
    }
}

#[test]
fn growing_items_keep_their_content_height_in_a_scrolling_column() {
    // Padding must not make the space look bounded further down.
    let (arena, root) = commit(&scroller(
        ScrollDirection::Vertical,
        rsx! {
            <HostElement style={{
                width: Length::percent(100.0),
                padding: Padding::uniform(Length::px(10.0)),
                layout: Layout::flex().column(),
            }}>
                <HostElement style={{
                    padding: Padding::uniform(Length::px(5.0)),
                    layout: Layout::flex().column(),
                }}>
                    {block(20.0, 20.0)}
                    <HostElement style={{ flex: flex().grow(1.0) }}>{block(20.0, 30.0)}</HostElement>
                </HostElement>
            </HostElement>
        },
    ));
    let outer = child_key(&arena, root, 0);
    let inner = child_key(&arena, outer, 0);
    assert_eq!(nth_child_snapshot(&arena, root, 0).height, 80.0);
    let heights: Vec<_> = sizes(&arena, inner, 2).iter().map(|s| s.1).collect();
    assert_eq!(heights, [20.0, 30.0]);
}

#[test]
fn growing_items_fill_the_min_height_of_a_scrolling_column() {
    let page = |content: f32| {
        commit(&scroller(
            ScrollDirection::Vertical,
            rsx! {
                <HostElement style={{
                    width: Length::percent(100.0),
                    min_height: Length::percent(100.0),
                    padding: Padding::uniform(Length::px(10.0)),
                    layout: Layout::flex().column(),
                }}>
                    <HostElement style={{ flex: flex().grow(1.0) }}>{block(20.0, content)}</HostElement>
                    {block(20.0, 20.0)}
                </HostElement>
            },
        ))
    };
    for (content, column, grown) in [(30.0, 100.0, 60.0), (150.0, 190.0, 150.0)] {
        let (arena, root) = page(content);
        assert_eq!(nth_child_snapshot(&arena, root, 0).height, column);
        let page = child_key(&arena, root, 0);
        assert_eq!(nth_child_snapshot(&arena, page, 0).height, grown);
        assert_eq!(nth_child_snapshot(&arena, page, 1).height, 20.0);
    }
}

#[test]
fn items_that_could_start_from_nothing_keep_their_content_height() {
    let (arena, root) = commit(&scroller(
        ScrollDirection::Vertical,
        rsx! {
            <HostElement style={{ width: Length::percent(100.0), layout: Layout::flex().column() }}>
                <HostElement style={{ flex: flex().grow(1.0), min_height: Length::px(0.0) }}>
                    {block(20.0, 30.0)}
                </HostElement>
                <HostElement style={{ flex: flex().basis(Length::px(0.0)).grow(1.0) }}>
                    {block(20.0, 40.0)}
                </HostElement>
            </HostElement>
        },
    ));
    let column = child_key(&arena, root, 0);
    let heights: Vec<_> = sizes(&arena, column, 2).iter().map(|s| s.1).collect();
    assert_eq!(heights, [30.0, 40.0]);
}

#[test]
fn growing_items_keep_their_content_width_in_a_scrolling_row() {
    let (arena, root) = commit(&scroller(
        ScrollDirection::Horizontal,
        rsx! {
            <HostElement style={{
                padding: Padding::uniform(Length::px(10.0)),
                layout: Layout::flex().row(),
            }}>
                {block(20.0, 20.0)}
                <HostElement style={{ flex: flex().grow(1.0) }}>{block(30.0, 20.0)}</HostElement>
            </HostElement>
        },
    ));
    let row = child_key(&arena, root, 0);
    assert_eq!(sizes(&arena, row, 2), [(20.0, 20.0), (30.0, 20.0)]);
}

#[test]
fn percentages_have_nothing_to_refer_to_in_a_scrolling_column() {
    let (arena, root) = commit(&scroller(
        ScrollDirection::Vertical,
        rsx! {
            <HostElement style={{
                width: Length::percent(100.0),
                gap: Length::percent(10.0),
                layout: Layout::flex().column(),
            }}>
                <HostElement style={{ flex: flex().basis(Length::percent(50.0)) }}>
                    {block(20.0, 30.0)}
                </HostElement>
                <HostElement style={{ min_height: Length::percent(50.0) }}>{block(20.0, 40.0)}</HostElement>
            </HostElement>
        },
    ));
    let column = child_key(&arena, root, 0);
    let heights: Vec<_> = sizes(&arena, column, 2).iter().map(|s| s.1).collect();
    assert_eq!(heights, [30.0, 40.0]);
    assert_eq!(nth_child_snapshot(&arena, root, 0).height, 70.0);
}
