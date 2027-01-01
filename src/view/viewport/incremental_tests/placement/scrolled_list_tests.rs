use super::*;
use crate::view::Text as HostText;
use crate::view::base_component::{Element, hit_test_roots};
use crate::view::layout::{CustomLayout, LayoutChildren, LayoutPolicy, LayoutSpace, Size};
use crate::view::node_arena::NodeKey;

const ROWS: usize = 200;
const VIEW: f32 = 100.0;

/// Where a list has its children.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Arrangement {
    Column,
    Row,
    /// Lines of two, whose bottoms are not in order.
    Wrapped,
    /// A policy puts them in an order of its own, and the first across many.
    Shuffled,
}

/// Puts its children below each other, far from their order.
#[derive(PartialEq)]
struct Shuffle;

impl LayoutPolicy for Shuffle {
    type Cache = ();

    fn measure(&self, children: &mut LayoutChildren<'_>, space: LayoutSpace, _: &mut ()) -> Size {
        for child in children.iter() {
            child.measure(space.child_space());
        }
        Size::new(VIEW, ROWS as f32 * 40.0)
    }

    fn place(&self, children: &mut LayoutChildren<'_>, _: Size, _: &mut ()) {
        for (index, child) in children.iter().enumerate() {
            child.place_at(0.0, (index * 73 % ROWS) as f32 * 40.0);
        }
    }
}

/// A scroller of many children of different sizes. `grown` makes one of them
/// 300px longer.
fn list(arrangement: Arrangement, grown: Option<usize>) -> RsxNode {
    use Arrangement::*;
    let rows = (0..ROWS)
        .map(|index| {
            let mut long = (10 + index % 3 * 15) as f32;
            if grown == Some(index) {
                long += 300.0;
            }
            if arrangement == Shuffled && index == 0 {
                long = 2000.0;
            }
            let long = Length::px(long);
            let (width, height) = match arrangement {
                Column | Shuffled => (Length::px(80.0), long),
                Row => (long, Length::px(80.0)),
                Wrapped => (Length::px(45.0), long),
            };
            // Reaches out of its row.
            let inner = Length::px(20.0);
            rsx! {
                <HostElement key={index} style={{ width: width, height: height }}>
                    <HostElement style={{ width: inner, height: inner }} />
                    <HostText>{"text"}</HostText>
                </HostElement>
            }
        })
        .collect::<Vec<_>>();
    let layout = match arrangement {
        Column | Shuffled => Layout::flow().column().no_wrap(),
        Row => Layout::flow().row().no_wrap(),
        Wrapped => Layout::flow().row().wrap(),
    };
    let direction = if arrangement == Row {
        ScrollDirection::Horizontal
    } else {
        ScrollDirection::Vertical
    };
    let custom = (arrangement == Shuffled).then(|| CustomLayout::new(Shuffle));
    rsx! {
        <HostElement custom_layout={custom} style={{
            layout: layout,
            width: Length::px(VIEW),
            height: Length::px(VIEW),
            scroll_direction: direction,
        }}>
            {rows}
        </HostElement>
    }
}

fn viewport(tree: &RsxNode) -> Viewport {
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);
    viewport.render_rsx(tree).expect("render");
    run_layout_for_test(&mut viewport, VIEW, VIEW);
    viewport
}

fn scroll_to(viewport: &mut Viewport, vertical: bool, offset: f32) {
    let root = viewport.scene.ui_root_keys[0];
    let arena = &viewport.scene.node_arena;
    let id = arena.get(root).unwrap().element.stable_id();
    let offset = if vertical {
        (0.0, offset)
    } else {
        (offset, 0.0)
    };
    crate::view::viewport::dispatch::set_scroll_offset_by_id(arena, root, id, offset);
}

/// Places every row again.
fn place_whole(viewport: &mut Viewport) {
    let root = viewport.scene.ui_root_keys[0];
    let mut node = viewport.scene.node_arena.get_mut(root).unwrap();
    let element = node.element.as_any_mut().downcast_mut::<Element>().unwrap();
    element.mark_layout_dirty();
    drop(node);
    run_layout_for_test(viewport, VIEW, VIEW);
}

/// Where every node is and whether it renders, and what a hit finds along the
/// middle of the view, by the order of the nodes in the tree.
fn observe(viewport: &Viewport, vertical: bool) -> (Vec<([f32; 4], bool)>, Vec<usize>) {
    fn collect(arena: &crate::view::node_arena::NodeArena, key: NodeKey, keys: &mut Vec<NodeKey>) {
        keys.push(key);
        for child in arena.children_of(key) {
            collect(arena, child, keys);
        }
    }
    let arena = &viewport.scene.node_arena;
    let roots = &viewport.scene.ui_root_keys;
    let mut keys = Vec::new();
    collect(arena, roots[0], &mut keys);
    let nodes = keys.iter().map(|key| {
        let node = arena.get(*key).unwrap().element.box_model_snapshot();
        let rect = [node.x, node.y, node.width, node.height];
        (rect, node.should_render)
    });
    let hits = (0..VIEW as usize).step_by(3).map(|along| {
        let along = along as f32 + 0.5;
        let (x, y) = if vertical {
            (70.0, along)
        } else {
            (along, 70.0)
        };
        let (_, hit) = hit_test_roots(arena, roots, x, y).expect("the list is hit");
        keys.iter().position(|key| *key == hit).unwrap()
    });
    (nodes.collect(), hits.collect())
}

/// Small steps, jumps, both ends, and back to rows left alone many times.
const OFFSETS: [f32; 22] = [
    20.0, 45.0, 90.0, 140.0, 150.0, 260.0, 230.0, 180.0, 1000.0, 1030.0, 1130.0, 900.0, 4000.0,
    4096.0, 4900.0, 1e6, 4700.0, 4600.0, 300.0, 200.0, 60.0, 0.0,
];

#[test]
fn a_scroll_places_the_children_near_the_edges_like_placing_all_of_them() {
    use Arrangement::*;
    for arrangement in [Column, Row, Wrapped, Shuffled] {
        let vertical = arrangement != Row;
        let tree = list(arrangement, None);
        let (mut some, mut whole) = (viewport(&tree), viewport(&tree));
        let mut placed = Vec::new();
        for offset in OFFSETS {
            scroll_to(&mut some, vertical, offset);
            let (_, profile) = run_layout_for_test_with_gate_profile(&mut some, VIEW, VIEW);
            placed.push(profile.child_place_calls);
            scroll_to(&mut whole, vertical, offset);
            place_whole(&mut whole);
            assert_eq!(
                observe(&some, vertical),
                observe(&whole, vertical),
                "{arrangement:?}, scrolled to {offset}"
            );
        }
        assert!(
            placed.iter().all(|placed| *placed < ROWS / 3),
            "{arrangement:?}: {placed:?}"
        );
    }
}

/// What changed out of view moves the rows after it, also if the same frame
/// scrolls.
#[test]
fn a_scroll_does_not_hide_a_change_out_of_view() {
    let mut some = viewport(&list(Arrangement::Column, None));
    let mut offset = 0.0;
    for grown in [Some(150), None, Some(3), Some(199)] {
        for step in [0.0, 130.0] {
            offset += step;
            scroll_to(&mut some, true, offset);
            run_layout_for_test(&mut some, VIEW, VIEW);
        }
        offset += 120.0;
        scroll_to(&mut some, true, offset);
        let tree = list(Arrangement::Column, grown);
        some.render_rsx(&tree).expect("render");
        run_layout_for_test(&mut some, VIEW, VIEW);

        let mut whole = viewport(&tree);
        scroll_to(&mut whole, true, offset);
        place_whole(&mut whole);
        assert_eq!(observe(&some, true), observe(&whole, true), "{grown:?}");
    }
    // To the end, which moved.
    scroll_to(&mut some, true, 1e6);
    run_layout_for_test(&mut some, VIEW, VIEW);
    let (_, hits) = observe(&some, true);
    let last_row = 1 + (ROWS - 1) * 3;
    assert!(hits.iter().all(|hit| *hit >= last_row), "{hits:?}");
}

/// Boxes in the lines of a scroller, with one out of the flow after every
/// tenth, all of them children of it. The first is as high as `first`.
fn lines((rows, first): (usize, f32)) -> RsxNode {
    let children = (0..rows)
        .flat_map(|index| {
            let height = Length::px(if index == 0 { first } else { 40.0 });
            let row = rsx! {
                <HostElement key={index} style={{ width: Length::px(VIEW), height: height }} />
            };
            let top = Length::px(index as f32 * 40.0);
            let positioned = (index % 10 == 9).then(|| {
                rsx! {
                    <HostElement key={ROWS + index} style={{
                        position: Position::absolute().left(Length::px(5.0)).top(top),
                        width: Length::px(10.0),
                        height: Length::px(10.0),
                    }} />
                }
            });
            [Some(row), positioned]
        })
        .flatten()
        .collect::<Vec<_>>();
    rsx! {
        <HostElement style={{
            width: Length::px(VIEW),
            height: Length::px(VIEW),
            scroll_direction: ScrollDirection::Vertical,
        }}>
            {children}
        </HostElement>
    }
}

/// Contents that change their length keep the scroll inside of them in the
/// same layout, and show what is there.
#[test]
fn a_scroller_of_lines_stays_within_contents_that_change() {
    for (before, after, offset) in [
        ((50, 2000.0), (50, 40.0), 3000.0),
        ((50, 2000.0), (50, 40.0), 1000.0),
        ((2, 2000.0), (2, 40.0), 1500.0),
        ((100, 40.0), (50, 40.0), 3000.0),
        ((10, 40.0), (100, 40.0), 1e6),
    ] {
        let mut some = viewport(&lines(before));
        if offset < 1e6 {
            scroll_to(&mut some, true, offset);
            run_layout_for_test(&mut some, VIEW, VIEW);
        }
        some.render_rsx(&lines(after)).expect("render");
        if offset == 1e6 {
            scroll_to(&mut some, true, offset);
        }
        run_layout_for_test(&mut some, VIEW, VIEW);

        let root = some.scene.ui_root_keys[0];
        let node = some.scene.node_arena.get(root).unwrap();
        let scroller = node.element.as_any().downcast_ref::<Element>().unwrap();
        let end = (scroller.layout_state.content_size.height - VIEW).max(0.0);
        let scrolled = scroller.children_space_offset().1;
        assert_eq!(scrolled, offset.min(end), "{before:?} to {after:?}");
        drop(node);

        let mut whole = viewport(&lines(after));
        scroll_to(&mut whole, true, offset);
        place_whole(&mut whole);
        assert_eq!(
            observe(&some, true),
            observe(&whole, true),
            "{before:?} to {after:?}"
        );
    }
}
