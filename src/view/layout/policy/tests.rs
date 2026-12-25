use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::{
    ChildSpace, ContentWidths, CustomLayout, LayoutChildren, LayoutData, LayoutPolicy, LayoutSpace,
    Size,
};
use crate::style::{Length, Padding, Position, ScrollDirection, TextWrap};
use crate::ui::{IntoPropValue, RsxNode, rsx};
use crate::view::Element as HostElement;
use crate::view::Text;
use crate::view::base_component::{Element, EventTarget, Text as TextNode};
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::test_support::{
    child_key, child_snapshot, commit_rsx_tree, get_element_mut, nth_child_snapshot,
};

/// Stacks children top to bottom with `gap` between them, shifted right by
/// an `Indent` child data.
#[derive(Clone)]
struct Column {
    gap: f32,
    /// Counts `measure` calls and records how many children each saw; not
    /// part of equality.
    probe: Rc<Probe>,
}

#[derive(Default)]
struct Probe {
    measures: Cell<usize>,
    children_seen: Cell<usize>,
}

impl PartialEq for Column {
    fn eq(&self, other: &Self) -> bool {
        self.gap == other.gap
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Indent(f32);

impl LayoutPolicy for Column {
    type Cache = Vec<f32>;

    fn measure(
        &self,
        children: &mut LayoutChildren<'_>,
        space: LayoutSpace,
        cache: &mut Vec<f32>,
    ) -> Size {
        self.probe.measures.set(self.probe.measures.get() + 1);
        self.probe.children_seen.set(children.len());
        cache.clear();
        let mut y = 0.0_f32;
        let mut width = 0.0_f32;
        for child in children.iter() {
            if child.index() > 0 {
                y += self.gap;
            }
            cache.push(y);
            let size = child.measure(space.child_space());
            let indent = child.data::<Indent>().map_or(0.0, |indent| indent.0);
            width = width.max(indent + size.width);
            y += size.height;
        }
        Size::new(width, y)
    }

    fn place(&self, children: &mut LayoutChildren<'_>, _bounds: Size, cache: &mut Vec<f32>) {
        for child in children.iter() {
            let indent = child.data::<Indent>().map_or(0.0, |indent| indent.0);
            child.place_at(indent, cache[child.index()]);
        }
    }
}

fn column(gap: f32, probe: &Rc<Probe>) -> CustomLayout {
    CustomLayout::new(Column {
        gap,
        probe: probe.clone(),
    })
}

fn block(width: f32, height: f32) -> RsxNode {
    rsx! {
        <HostElement style={{
            width: Length::px(width),
            height: Length::px(height),
        }} />
    }
}

fn layout(arena: &mut NodeArena, root: NodeKey) {
    let mut viewport = crate::view::viewport::Viewport::new();
    crate::view::viewport::layout_artifact_style_scene_for_test(
        &mut viewport,
        arena,
        root,
        [800.0, 600.0],
    );
}

fn commit(tree: &RsxNode) -> (NodeArena, NodeKey) {
    let mut arena = NodeArena::new();
    let root = commit_rsx_tree(&mut arena, tree)[0];
    layout(&mut arena, root);
    (arena, root)
}

/// Where the child at `index` of `parent` appears, scrolling included.
fn origin(arena: &NodeArena, parent: NodeKey, index: usize) -> (f32, f32) {
    let snapshot = nth_child_snapshot(arena, parent, index);
    let [dx, dy] = arena.viewport_offset(child_key(arena, parent, index));
    (snapshot.x + dx, snapshot.y + dy)
}

#[test]
fn children_sit_at_content_origin_plus_policy_offsets_under_padding_and_scroll() {
    let probe = Rc::new(Probe::default());
    let tree = rsx! {
        <HostElement
            custom_layout={column(4.0, &probe)}
            style={{
                width: Length::px(200.0),
                height: Length::px(100.0),
                padding: Padding::uniform(Length::px(10.0)),
                scroll_direction: ScrollDirection::Vertical,
            }}
        >
            {block(50.0, 60.0)}
            <HostElement layout_data={LayoutData::new(Indent(7.0))} style={{
                width: Length::px(30.0),
                height: Length::px(80.0),
            }} />
        </HostElement>
    };
    let (mut arena, root) = commit(&tree);
    assert_eq!(origin(&arena, root, 0), (10.0, 10.0));
    assert_eq!(origin(&arena, root, 1), (17.0, 74.0));

    get_element_mut::<Element>(&arena, root).set_scroll_offset((0.0, 25.0));
    layout(&mut arena, root);
    assert_eq!(origin(&arena, root, 0), (10.0, -15.0));
    assert_eq!(origin(&arena, root, 1), (17.0, 49.0));
}

#[test]
fn padding_inside_a_scroll_container_leaves_the_space_unbounded() {
    #[derive(PartialEq)]
    struct Fill;
    impl LayoutPolicy for Fill {
        type Cache = ();
        fn measure(&self, _: &mut LayoutChildren<'_>, space: LayoutSpace, _: &mut ()) -> Size {
            Size::new(
                10.0,
                if space.height().is_finite() {
                    20.0
                } else {
                    30.0
                },
            )
        }
        fn place(&self, _: &mut LayoutChildren<'_>, _: Size, _: &mut ()) {}
    }
    let tree = rsx! {
        <HostElement style={{
            width: Length::px(200.0),
            height: Length::px(100.0),
            scroll_direction: ScrollDirection::Vertical,
        }}>
            <HostElement
                custom_layout={CustomLayout::new(Fill)}
                style={{ padding: Padding::uniform(Length::px(10.0)) }}
            />
        </HostElement>
    };
    let (arena, root) = commit(&tree);
    assert_eq!(nth_child_snapshot(&arena, root, 0).height, 50.0);
}

#[test]
fn auto_container_takes_measured_size_and_scroll_range_follows_placement() {
    let probe = Rc::new(Probe::default());
    let tree = rsx! {
        <HostElement style={{ width: Length::px(400.0) }}>
            <HostElement
                custom_layout={column(4.0, &probe)}
                style={{ padding: Padding::uniform(Length::px(10.0)) }}
            >
                {block(50.0, 60.0)}
                {block(90.0, 20.0)}
            </HostElement>
            <HostElement
                custom_layout={column(4.0, &probe)}
                style={{
                    width: Length::px(200.0),
                    height: Length::px(50.0),
                    scroll_direction: ScrollDirection::Vertical,
                }}
            >
                {block(50.0, 60.0)}
                {block(90.0, 20.0)}
            </HostElement>
        </HostElement>
    };
    let (mut arena, root) = commit(&tree);
    let auto = nth_child_snapshot(&arena, root, 0);
    assert_eq!((auto.width, auto.height), (90.0 + 20.0, 84.0 + 20.0));

    // Content is 84 tall in a 50 tall box: scrolling past the end stops at
    // 34, where the last child's bottom meets the box's bottom.
    let scroller = child_key(&arena, root, 1);
    let scroller_y = nth_child_snapshot(&arena, root, 1).y;
    get_element_mut::<Element>(&arena, scroller).set_scroll_offset((0.0, 1000.0));
    layout(&mut arena, root);
    assert_eq!(
        get_element_mut::<Element>(&arena, scroller).get_scroll_offset(),
        (0.0, 34.0)
    );
    assert_eq!(origin(&arena, scroller, 1).1, scroller_y + 64.0 - 34.0);
}

#[test]
fn layout_reruns_only_when_policy_children_or_layout_data_change() {
    let probe = Rc::new(Probe::default());
    let tree = rsx! {
        <HostElement custom_layout={column(4.0, &probe)}>
            {block(50.0, 60.0)}
            {block(50.0, 20.0)}
        </HostElement>
    };
    let (mut arena, root) = commit(&tree);
    let after_first = probe.measures.get();
    assert!(after_first >= 1);

    // The reconciler compares prop values: an equal policy is no change.
    assert_eq!(
        column(4.0, &probe).into_prop_value(),
        column(4.0, &probe).into_prop_value()
    );
    assert_ne!(
        column(4.0, &probe).into_prop_value(),
        column(8.0, &probe).into_prop_value()
    );
    get_element_mut::<Element>(&arena, root).set_custom_layout(Some(column(4.0, &probe)));
    layout(&mut arena, root);
    assert_eq!(probe.measures.get(), after_first);

    get_element_mut::<Element>(&arena, root).set_custom_layout(Some(column(8.0, &probe)));
    layout(&mut arena, root);
    assert_eq!(probe.measures.get(), after_first + 1);
    assert_eq!(origin(&arena, root, 1).1, 68.0);

    let child = child_key(&arena, root, 1);
    get_element_mut::<Element>(&arena, child).set_layout_data(Some(LayoutData::new(Indent(5.0))));
    layout(&mut arena, root);
    assert_eq!(probe.measures.get(), after_first + 2);
    assert_eq!(origin(&arena, root, 1).0, 5.0);
    get_element_mut::<Element>(&arena, child).set_layout_data(Some(LayoutData::new(Indent(5.0))));
    layout(&mut arena, root);
    assert_eq!(probe.measures.get(), after_first + 2);

    crate::view::renderer_adapter::arena_remove_child(&mut arena, root, 0);
    layout(&mut arena, root);
    assert_eq!(probe.measures.get(), after_first + 3);
    assert_eq!(probe.children_seen.get(), 1);
    assert_eq!(origin(&arena, root, 0), (5.0, 0.0));
}

#[test]
fn absolute_children_bypass_policy_and_keep_their_position() {
    let probe = Rc::new(Probe::default());
    let container = |custom_layout: Option<CustomLayout>| {
        rsx! {
            <HostElement custom_layout={custom_layout} style={{
                width: Length::px(200.0),
                height: Length::px(100.0),
                padding: Padding::uniform(Length::px(10.0)),
            }}>
                {block(50.0, 60.0)}
                <HostElement style={{
                    position: Position::absolute()
                        .left(Length::px(5.0))
                        .top(Length::px(7.0)),
                    width: Length::px(20.0),
                    height: Length::px(20.0),
                }} />
            </HostElement>
        }
    };
    let (custom, custom_root) = commit(&container(Some(column(0.0, &probe))));
    let (plain, plain_root) = commit(&container(None));
    assert_eq!(probe.children_seen.get(), 1);
    assert_eq!(origin(&custom, custom_root, 0), (10.0, 10.0));
    assert_eq!(
        origin(&custom, custom_root, 1),
        origin(&plain, plain_root, 1)
    );
}

#[test]
fn unplaced_children_go_to_origin_at_measured_size() {
    #[derive(PartialEq)]
    struct Lazy;
    impl LayoutPolicy for Lazy {
        type Cache = ();
        fn measure(&self, children: &mut LayoutChildren<'_>, _: LayoutSpace, _: &mut ()) -> Size {
            // Placing while measuring is ignored; NaN is clamped.
            if let Some(child) = children.get(0) {
                child.place_at(40.0, 40.0);
            }
            Size::new(f32::NAN, -1.0)
        }
        fn place(&self, _: &mut LayoutChildren<'_>, _: Size, _: &mut ()) {}
    }
    let tree = rsx! {
        <HostElement custom_layout={CustomLayout::new(Lazy)}>
            {block(50.0, 60.0)}
        </HostElement>
    };
    let (arena, root) = commit(&tree);
    let child = nth_child_snapshot(&arena, root, 0);
    assert_eq!(
        (child.x, child.y, child.width, child.height),
        (0.0, 0.0, 50.0, 60.0)
    );
    let container = child_snapshot(&arena, root);
    assert_eq!((container.width, container.height), (0.0, 0.0));
}

#[test]
fn dropping_a_placed_size_returns_the_child_to_its_measured_size() {
    #[derive(PartialEq)]
    struct Stretch(bool);
    impl LayoutPolicy for Stretch {
        type Cache = ();
        fn measure(
            &self,
            children: &mut LayoutChildren<'_>,
            space: LayoutSpace,
            _: &mut (),
        ) -> Size {
            let mut height = 0.0_f32;
            for child in children.iter() {
                height = height.max(child.measure(space.child_space()).height);
            }
            Size::new(space.width(), height)
        }
        fn place(&self, children: &mut LayoutChildren<'_>, bounds: Size, _: &mut ()) {
            for child in children.iter() {
                if self.0 && child.width_is_auto() {
                    let height = child.size().height;
                    child.place(crate::ui::Rect::new(0.0, 0.0, bounds.width, height));
                } else {
                    child.place_at(0.0, 0.0);
                }
            }
        }
    }
    let tree = rsx! {
        <HostElement custom_layout={CustomLayout::new(Stretch(true))} style={{
            width: Length::px(200.0),
        }}>
            <HostElement style={{ layout: crate::style::Layout::flow().row().no_wrap() }}>
                {block(50.0, 20.0)}
            </HostElement>
        </HostElement>
    };
    let (mut arena, root) = commit(&tree);
    assert_eq!(nth_child_snapshot(&arena, root, 0).width, 200.0);

    get_element_mut::<Element>(&arena, root)
        .set_custom_layout(Some(CustomLayout::new(Stretch(false))));
    layout(&mut arena, root);
    assert_eq!(nth_child_snapshot(&arena, root, 0).width, 50.0);
}

/// Measures every child at `width` and records the content widths it
/// reports.
#[derive(Clone)]
struct Widths {
    width: f32,
    seen: Rc<RefCell<Vec<Option<(f32, f32)>>>>,
}

impl PartialEq for Widths {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
    }
}

impl LayoutPolicy for Widths {
    type Cache = ();

    fn measure(&self, children: &mut LayoutChildren<'_>, _: LayoutSpace, _: &mut ()) -> Size {
        let mut seen = self.seen.borrow_mut();
        seen.clear();
        for child in children.iter() {
            child.measure(ChildSpace::new(self.width, f32::INFINITY));
            seen.push(child.min_content_width().zip(child.max_content_width()));
        }
        Size::new(self.width, 0.0)
    }

    fn place(&self, children: &mut LayoutChildren<'_>, _: Size, _: &mut ()) {
        for child in children.iter() {
            child.place_at(0.0, 0.0);
        }
    }
}

fn widths(width: f32, seen: &Rc<RefCell<Vec<Option<(f32, f32)>>>>) -> CustomLayout {
    CustomLayout::new(Widths {
        width,
        seen: seen.clone(),
    })
}

const SENTENCE: &str = "a lengthy sentence of words";

#[test]
fn text_reports_its_longest_word_and_its_unbroken_width() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let inner = Rc::new(RefCell::new(Vec::new()));
    let tree = rsx! {
        <HostElement custom_layout={widths(400.0, &seen)} style={{ width: Length::px(400.0) }}>
            <Text>{SENTENCE}</Text>
            <Text>sentence</Text>
            <Text style={{ text_wrap: TextWrap::NoWrap }}>{SENTENCE}</Text>
            // An empty box reports its insets.
            <HostElement style={{ padding: Padding::uniform(Length::px(5.0)) }} />
            // A child that cannot tell leaves its containers unable to.
            <HostElement>
                <HostElement custom_layout={widths(10.0, &inner)} />
            </HostElement>
            <HostElement style={{ layout: crate::style::Layout::flex().row() }}>
                <Text>{SENTENCE}</Text>
                <HostElement custom_layout={widths(10.0, &inner)} />
            </HostElement>
        </HostElement>
    };
    let _ = commit(&tree);
    let seen = seen.borrow();
    assert_eq!(seen[3..], [Some((10.0, 10.0)), None, None]);
    let (sentence, word, unwrapped) = (seen[0].unwrap(), seen[1].unwrap(), seen[2].unwrap());
    assert!(sentence.0 < sentence.1);
    assert!((sentence.0 - word.1).abs() < 0.01, "{sentence:?} {word:?}");
    assert_eq!(unwrapped.0, unwrapped.1);
    assert!((unwrapped.1 - sentence.1).abs() < 0.01);
}

#[test]
fn content_widths_follow_the_content_not_the_measured_width() {
    let narrow = Rc::new(RefCell::new(Vec::new()));
    let wide = Rc::new(RefCell::new(Vec::new()));
    let tree = rsx! {
        <HostElement style={{ width: Length::px(400.0) }}>
            <HostElement custom_layout={widths(30.0, &narrow)} style={{ width: Length::px(400.0) }}>
                <Text>{SENTENCE}</Text>
            </HostElement>
            <HostElement custom_layout={widths(400.0, &wide)} style={{ width: Length::px(400.0) }}>
                <Text>{SENTENCE}</Text>
            </HostElement>
        </HostElement>
    };
    let (mut arena, root) = commit(&tree);
    let text = child_key(&arena, child_key(&arena, root, 0), 0);
    let measured = nth_child_snapshot(&arena, child_key(&arena, root, 0), 0).width;
    let before = narrow.borrow()[0].unwrap();
    assert!(measured < before.1);
    assert_eq!(narrow.borrow()[0], wide.borrow()[0]);

    // Asking from outside a layout pass measures nothing.
    let (asked, work) = crate::ui::profile_ui_work(|| {
        let node = arena.get(text).unwrap();
        node.element.content_widths(&arena).unwrap()
    });
    assert_eq!(work.measure_calls, 0);
    assert_eq!((asked.min, asked.max), before);

    get_element_mut::<TextNode>(&arena, text).set_text(format!("{SENTENCE} extraordinarily"));
    layout(&mut arena, root);
    let after = narrow.borrow()[0].unwrap();
    assert!(after.0 > before.0 && after.1 > before.1);
}

#[test]
fn first_baseline_reads_through_the_policy_and_measures_unmeasured_children() {
    #[derive(PartialEq)]
    struct Baselines(Rc<RefCell<Vec<Option<f32>>>>);
    impl LayoutPolicy for Baselines {
        type Cache = ();
        fn measure(&self, children: &mut LayoutChildren<'_>, _: LayoutSpace, _: &mut ()) -> Size {
            // Asks without measuring first.
            *self.0.borrow_mut() = children
                .iter()
                .map(|child| child.first_baseline())
                .collect();
            Size::new(0.0, 0.0)
        }
        fn place(&self, children: &mut LayoutChildren<'_>, _: Size, _: &mut ()) {
            for child in children.iter() {
                child.place_at(0.0, 0.0);
            }
        }
    }
    let seen = Rc::new(RefCell::new(Vec::new()));
    let tree = rsx! {
        <HostElement custom_layout={CustomLayout::new(Baselines(seen.clone()))}>
            <HostElement style={{ padding: Padding::uniform(Length::px(10.0)) }}>
                <Text>{SENTENCE}</Text>
            </HostElement>
            {block(50.0, 20.0)}
        </HostElement>
    };
    let (arena, root) = commit(&tree);
    let inline = arena.get(child_key(&arena, root, 0)).unwrap();
    let expected = inline.element.first_baseline(&arena);
    assert!(expected.is_some());
    assert_eq!(*seen.borrow(), vec![expected, None]);
}

#[test]
fn inline_root_widths_follow_atomic_children_not_their_measured_width() {
    let narrow = Rc::new(RefCell::new(Vec::new()));
    let wide = Rc::new(RefCell::new(Vec::new()));
    // An inline root holding a flex row whose text wraps when narrow.
    let cell = || {
        rsx! {
            <HostElement>
                <HostElement style={{ layout: crate::style::Layout::flex().row() }}>
                    <Text>{SENTENCE}</Text>
                </HostElement>
            </HostElement>
        }
    };
    let tree = rsx! {
        <HostElement style={{ width: Length::px(800.0) }}>
            <HostElement custom_layout={widths(60.0, &narrow)} style={{ width: Length::px(800.0) }}>
                {cell()}
            </HostElement>
            <HostElement custom_layout={widths(800.0, &wide)} style={{ width: Length::px(800.0) }}>
                {cell()}
            </HostElement>
        </HostElement>
    };
    let _ = commit(&tree);
    let (narrow, wide) = (narrow.borrow()[0].unwrap(), wide.borrow()[0].unwrap());
    assert_eq!(narrow, wide);
    assert!(narrow.0 < narrow.1 && narrow.1 > 60.0, "{narrow:?}");
}

#[test]
fn a_policy_reports_its_content_widths_and_baseline_inside_the_insets() {
    #[derive(PartialEq)]
    struct Reporting;
    impl LayoutPolicy for Reporting {
        type Cache = ();
        fn measure(&self, _: &mut LayoutChildren<'_>, _: LayoutSpace, _: &mut ()) -> Size {
            Size::new(60.0, 20.0)
        }
        fn place(&self, _: &mut LayoutChildren<'_>, _: Size, _: &mut ()) {}
        fn content_widths(&self, _: &()) -> Option<ContentWidths> {
            Some(ContentWidths::new(30.0, 90.0))
        }
        fn first_baseline(&self, _: &()) -> Option<f32> {
            Some(12.0)
        }
    }
    let tree = rsx! {
        <HostElement style={{ width: Length::px(400.0) }}>
            <HostElement
                custom_layout={CustomLayout::new(Reporting)}
                style={{ padding: Padding::uniform(Length::px(10.0)) }}
            />
        </HostElement>
    };
    let (arena, root) = commit(&tree);
    let node = arena.get(child_key(&arena, root, 0)).unwrap();
    assert_eq!(
        node.element.content_widths(&arena),
        Some(ContentWidths::new(50.0, 110.0))
    );
    assert_eq!(node.element.first_baseline(&arena), Some(22.0));
}
