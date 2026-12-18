use crate::style::{Align, CrossSize, JustifyContent, Layout, Length, Padding};
use crate::ui::{RsxNode, rsx};
use crate::view::Element as HostElement;
use crate::view::Text;
use crate::view::layout::ContentWidths;
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::test_support::{child_key, child_snapshot, commit_rsx_tree};

const SENTENCE: &str = "a lengthy sentence of words";

fn commit(tree: &RsxNode) -> (NodeArena, NodeKey) {
    let mut arena = NodeArena::new();
    let root = commit_rsx_tree(&mut arena, tree)[0];
    let mut viewport = crate::view::viewport::Viewport::new();
    crate::view::viewport::layout_artifact_style_scene_for_test(
        &mut viewport,
        &mut arena,
        root,
        [800.0, 600.0],
    );
    (arena, root)
}

fn widths(arena: &NodeArena, key: NodeKey) -> ContentWidths {
    let node = arena.get(key).expect("node is in the arena");
    node.element
        .content_widths(arena)
        .expect("measured node reports its content widths")
}

fn assert_close(actual: ContentWidths, expected: (f32, f32)) {
    assert!(
        (actual.min - expected.0).abs() < 0.01 && (actual.max - expected.1).abs() < 0.01,
        "{actual:?} != {expected:?}"
    );
}

/// A 100 px wide block next to a sentence, laid out as `layout`.
fn container(layout: Layout) -> RsxNode {
    rsx! {
        <HostElement style={{ layout: layout, gap: Length::px(10.0) }}>
            <HostElement style={{ width: Length::px(100.0), height: Length::px(10.0) }} />
            <Text>{SENTENCE}</Text>
        </HostElement>
    }
}

#[test]
fn rows_add_children_and_gaps_while_columns_and_wrapping_take_the_widest() {
    let tree = rsx! {
        <HostElement style={{
            width: Length::px(800.0),
            layout: Layout::flow().column().no_wrap(),
        }}>
            {container(Layout::flex().row().into())}
            {container(Layout::flex().column().into())}
            {container(Layout::flow().row().wrap().into())}
        </HostElement>
    };
    let (arena, root) = commit(&tree);
    let text = widths(&arena, child_key(&arena, child_key(&arena, root, 0), 1));
    assert!(text.min < 100.0 && text.max > 100.0, "{text:?}");

    let row = widths(&arena, child_key(&arena, root, 0));
    assert_close(row, (100.0 + 10.0 + text.min, 100.0 + 10.0 + text.max));
    let column = widths(&arena, child_key(&arena, root, 1));
    assert_close(column, (100.0, text.max));
    let wrapping = widths(&arena, child_key(&arena, root, 2));
    assert_close(wrapping, (100.0, 100.0 + 10.0 + text.max));
}

#[test]
fn inline_root_reports_its_text_plus_its_padding() {
    let tree = rsx! {
        <HostElement style={{
            width: Length::px(800.0),
            layout: Layout::flow().column().no_wrap(),
        }}>
            <HostElement style={{ padding: Padding::uniform(Length::px(10.0)) }}>
                <Text>{SENTENCE}</Text>
            </HostElement>
            <Text>{SENTENCE}</Text>
        </HostElement>
    };
    let (arena, root) = commit(&tree);
    let text = widths(&arena, child_key(&arena, root, 1));
    let inline = widths(&arena, child_key(&arena, root, 0));
    assert_close(inline, (text.min + 20.0, text.max + 20.0));
}

fn baseline(arena: &NodeArena, key: NodeKey) -> Option<f32> {
    arena
        .get(key)
        .expect("node is in the arena")
        .element
        .first_baseline(arena)
}

fn block(height: f32) -> RsxNode {
    rsx! {
        <HostElement style={{ width: Length::px(40.0), height: Length::px(height) }} />
    }
}

#[test]
fn text_and_inline_roots_report_their_first_line_baseline() {
    let tree = rsx! {
        <HostElement style={{
            width: Length::px(800.0),
            layout: Layout::flow().column().no_wrap(),
        }}>
            <Text>{SENTENCE}</Text>
            <HostElement style={{ padding: Padding::uniform(Length::px(10.0)) }}>
                <Text>{SENTENCE}</Text>
            </HostElement>
            {block(20.0)}
        </HostElement>
    };
    let (arena, root) = commit(&tree);
    let text_key = child_key(&arena, root, 0);
    let text = baseline(&arena, text_key).expect("text has a baseline");
    assert!(text > 0.0 && text < child_snapshot(&arena, text_key).height);
    let inline = baseline(&arena, child_key(&arena, root, 1)).expect("inline root");
    assert!((inline - (text + 10.0)).abs() < 0.01, "{inline} {text}");
    assert_eq!(baseline(&arena, child_key(&arena, root, 2)), None);
}

#[test]
fn an_inline_root_holding_only_a_box_reports_the_text_inside_it() {
    let tree = rsx! {
        <HostElement style={{
            width: Length::px(800.0),
            layout: Layout::flow().column().no_wrap(),
        }}>
            <HostElement style={{ padding: Padding::uniform(Length::px(10.0)) }}>
                <HostElement style={{ layout: Layout::flex().row().align(Align::Center) }}>
                    {block(60.0)}
                    <Text>{SENTENCE}</Text>
                </HostElement>
            </HostElement>
        </HostElement>
    };
    let (arena, root) = commit(&tree);
    let cell = child_key(&arena, root, 0);
    let text_key = child_key(&arena, child_key(&arena, cell, 0), 1);
    let placed_y = child_snapshot(&arena, text_key).y - child_snapshot(&arena, cell).y;
    let expected = placed_y + baseline(&arena, text_key).expect("text has a baseline");
    let reported = baseline(&arena, cell).expect("cell has a baseline");
    assert!((reported - expected).abs() < 0.01, "{reported} {expected}");
}

#[test]
fn a_column_skips_children_without_text() {
    let tree = rsx! {
        <HostElement style={{ layout: Layout::flex().column(), gap: Length::px(5.0) }}>
            {block(30.0)}
            <Text>{SENTENCE}</Text>
        </HostElement>
    };
    let (arena, root) = commit(&tree);
    let text = baseline(&arena, child_key(&arena, root, 1)).expect("text has a baseline");
    let column = baseline(&arena, root).expect("column has a baseline");
    assert!(
        (column - (30.0 + 5.0 + text)).abs() < 0.01,
        "{column} {text}"
    );
}

#[test]
fn container_baseline_matches_where_its_child_is_placed() {
    let row = |align: Align| -> Layout {
        Layout::flex()
            .row()
            .cross_size(CrossSize::Fit)
            .align(align)
            .into()
    };
    let centered_column: Layout = Layout::flex()
        .column()
        .cross_size(CrossSize::Fit)
        .justify_content(JustifyContent::Center)
        .into();
    // (layout, height, top padding, tall sibling before the text)
    let cases = [
        (row(Align::Center), None, 0.0, true),
        (row(Align::End), None, 0.0, true),
        (row(Align::Center), None, 7.0, true),
        (centered_column, Some(200.0), 0.0, false),
        (centered_column, Some(200.0), 7.0, false),
    ];
    for (layout, height, padding_top, sibling) in cases {
        let padding = Padding::uniform(Length::px(0.0)).top(Length::px(padding_top));
        let height = height.map(Length::px);
        let tree = rsx! {
            <HostElement style={{ width: Length::px(800.0) }}>
                <HostElement style={{ layout: layout, height: height, padding: padding }}>
                    {sibling.then(|| block(60.0))}
                    <Text>{SENTENCE}</Text>
                </HostElement>
            </HostElement>
        };
        let (arena, root) = commit(&tree);
        let container = child_key(&arena, root, 0);
        let text_index = usize::from(sibling);
        let text_key = child_key(&arena, container, text_index);
        let placed_y = child_snapshot(&arena, text_key).y - child_snapshot(&arena, container).y;
        let expected = placed_y + baseline(&arena, text_key).expect("text has a baseline");
        let reported = baseline(&arena, container).expect("container has a baseline");
        assert!(
            placed_y > 0.0 && (reported - expected).abs() < 0.01,
            "{layout:?} padding {padding_top}: reported {reported}, placed {expected}"
        );
    }
}
