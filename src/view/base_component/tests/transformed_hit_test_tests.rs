//! Hits inside transformed elements: a clip stays where it is drawn, while
//! the content under it moves.
use super::*;
use crate::style::{Padding, Perspective, Scale};
use crate::view::base_component::hit_test_stacked;
use crate::view::popup_stack::PopupStack;

struct Pager {
    arena: NodeArena,
    root: NodeKey,
    window: NodeKey,
    /// Two 100px pages side by side.
    pages: [NodeKey; 2],
}

/// A page that takes its turn in the strip, or one at `escape`.
fn page(escape: Option<(f32, ClipMode)>) -> Element {
    let mut style = Style::new();
    style.insert(PropertyId::Width, ParsedValue::Length(Length::px(100.0)));
    style.insert(PropertyId::Height, ParsedValue::Length(Length::px(100.0)));
    if let Some((x, clip)) = escape {
        let position = Position::absolute()
            .left(Length::px(x))
            .top(Length::px(0.0))
            .clip(clip);
        style.insert(PropertyId::Position, ParsedValue::position(position));
    }
    let mut page = Element::new(0.0, 0.0, 100.0, 100.0);
    page.apply_style(style);
    page
}

/// A strip of two pages, moved by `transform` about its top left corner,
/// under a 100px square window.
fn pager(transform: Transform, escape: Option<(f32, ClipMode)>) -> Pager {
    let mut strip = Element::new(0.0, 0.0, 200.0, 100.0);
    let mut style = Style::new();
    let row = ParsedValue::Layout(Layout::flow().row().no_wrap().into());
    style.insert(PropertyId::Layout, row);
    style.set_transform(transform);
    style.set_transform_origin(TransformOrigin::px(0.0, 0.0));
    strip.apply_style(style);
    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(Element::new(0.0, 0.0, 400.0, 300.0)));
    let window = Element::new(0.0, 0.0, 100.0, 100.0);
    let window = commit_child(&mut arena, root, Box::new(window));
    let strip = commit_child(&mut arena, window, Box::new(strip));
    let first = commit_child(&mut arena, strip, Box::new(page(None)));
    let second = commit_child(&mut arena, strip, Box::new(page(escape)));
    measure_and_place(
        &mut arena,
        root,
        constraints(400.0, 300.0),
        placement(400.0, 300.0),
    );
    Pager {
        arena,
        root,
        window,
        pages: [first, second],
    }
}

fn moved_by(x: f32) -> Transform {
    Transform::new([Translate::x(Length::px(x))])
}

#[test]
fn a_page_moved_under_a_window_is_hit_only_there() {
    let pager = pager(moved_by(-100.0), None);
    let hit = |x| hit_test(&pager.arena, pager.root, x, 50.0);
    assert_eq!(hit(50.0), Some(pager.pages[1]));
    // The window cuts what is right of it.
    let moved_out = self::pager(moved_by(50.0), None);
    let hit = |x| hit_test(&moved_out.arena, moved_out.root, x, 50.0);
    assert_eq!(hit(75.0), Some(moved_out.pages[0]));
    assert_eq!(hit(25.0), Some(moved_out.window));
    assert_eq!(hit(125.0), Some(moved_out.root));
}

#[test]
fn a_window_clips_turned_and_scaled_pages_where_it_is() {
    // Half the size, both pages show in the window.
    let transform = Transform::new([Scale::uniform(0.5)]);
    let halved = pager(transform, None);
    let hit = |x| hit_test(&halved.arena, halved.root, x, 25.0);
    assert_eq!(hit(25.0), Some(halved.pages[0]));
    assert_eq!(hit(75.0), Some(halved.pages[1]));

    // Turned a half turn about the corner between them, they swap places.
    let transform = Transform::new([
        Translate::xy(Length::px(200.0), Length::px(100.0)),
        Rotate::z(Angle::deg(180.0)),
    ]);
    let turned = pager(transform, None);
    let hit = |x| hit_test(&turned.arena, turned.root, x, 50.0);
    assert_eq!(hit(50.0), Some(turned.pages[1]));
    assert_eq!(hit(150.0), Some(turned.root));
}

#[test]
fn what_escapes_a_transformed_strip_is_hit_where_it_is_drawn() {
    // Anchored to the strip, the page is still cut by the window around it.
    let anchored = pager(moved_by(50.0), Some((0.0, ClipMode::AnchorParent)));
    let hit = |x| hit_test(&anchored.arena, anchored.root, x, 50.0);
    assert_eq!(hit(75.0), Some(anchored.pages[1]));
    assert_eq!(hit(125.0), Some(anchored.root));

    // The viewport's clip does not move with the strip.
    let fixed = pager(moved_by(-100.0), Some((120.0, ClipMode::Viewport)));
    let hit = |x| hit_test(&fixed.arena, fixed.root, x, 50.0);
    assert_eq!(hit(110.0), Some(fixed.pages[1]));
}

#[test]
fn a_popup_is_hit_through_the_transforms_around_it() {
    for escape in [None, Some((100.0, ClipMode::Viewport))] {
        let pager = pager(moved_by(-100.0), escape);
        let popup = pager.pages[1];
        let mut stack = PopupStack::new();
        stack.register(pager.arena.get(popup).unwrap().element.stable_id());
        let hit = |x| hit_test_stacked(&pager.arena, &stack, x, 50.0);
        assert_eq!(hit(50.0), Some((pager.root, popup)), "{escape:?}");
        // Where it would be without the transform.
        assert_eq!(hit(150.0), None, "{escape:?}");
    }
}

/// Nothing cuts children that fit, so a transform shows one over its
/// parent's padding.
#[test]
fn a_child_moved_over_its_parents_padding_is_hit() {
    let mut root = Element::new(0.0, 0.0, 200.0, 200.0);
    let mut style = Style::new();
    style.set_padding(Padding::uniform(Length::px(40.0)));
    root.apply_style(style);
    let mut child = Element::new(0.0, 0.0, 50.0, 50.0);
    let mut style = Style::new();
    style.set_transform(moved_by(-30.0));
    child.apply_style(style);

    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(root));
    let child = commit_child(&mut arena, root, Box::new(child));
    measure_and_place(
        &mut arena,
        root,
        constraints(200.0, 200.0),
        placement(200.0, 200.0),
    );
    assert_eq!(hit_test(&arena, root, 20.0, 60.0), Some(child));
}

fn moved_out(transform: Transform, origin: TransformOrigin) -> (NodeArena, NodeKey, NodeKey) {
    let mut child = Element::new(0.0, 0.0, 100.0, 100.0);
    let mut style = Style::new();
    style.set_transform(transform);
    style.set_transform_origin(origin);
    child.apply_style(style);
    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(Element::new(0.0, 0.0, 400.0, 300.0)));
    let middle = Element::new(0.0, 0.0, 120.0, 120.0);
    let middle = commit_child(&mut arena, root, Box::new(middle));
    let parent = Element::new(0.0, 0.0, 110.0, 110.0);
    let parent = commit_child(&mut arena, middle, Box::new(parent));
    let child = commit_child(&mut arena, parent, Box::new(child));
    measure_and_place(
        &mut arena,
        root,
        constraints(400.0, 300.0),
        placement(400.0, 300.0),
    );
    (arena, root, child)
}

#[test]
fn a_child_moved_out_of_parents_that_do_not_clip_is_hit() {
    let (arena, root, child) = moved_out(moved_by(200.0), TransformOrigin::px(0.0, 0.0));
    assert_eq!(hit_test(&arena, root, 250.0, 50.0), Some(child));
    assert_eq!(hit_test(&arena, root, 350.0, 50.0), Some(root));
}

/// Turned by 60 degrees about its middle, seen from 400px, the right edge is
/// drawn 25 / (1 + 43.3 / 400) = 22.6px from the middle, the left one 28px.
#[test]
fn a_tilted_element_is_hit_where_it_is_drawn() {
    let tilted = |degrees| {
        let transform = Transform::new([Perspective::px(400.0), Rotate::y(Angle::deg(degrees))]);
        moved_out(transform, TransformOrigin::px(50.0, 50.0))
    };
    let (arena, root, child) = tilted(60.0);
    let hits = |x| hit_test(&arena, root, x, 50.0) == Some(child);
    let near = [21.0, 23.0, 72.0, 74.0].map(hits);
    assert_eq!(near, [false, true, true, false]);

    // Edge-on there is nothing to hit.
    let (arena, root, child) = tilted(90.0);
    assert_ne!(hit_test(&arena, root, 50.0, 50.0), Some(child));
}
