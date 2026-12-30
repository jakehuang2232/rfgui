//! The width that elements sized by their content offer to it.

use crate::style::{Layout, Length, Position as StylePosition, flex};
use crate::ui::{RsxNode, rsx};
use crate::view::base_component::BoxModelSnapshot;
use crate::view::node_arena::NodeArena;
use crate::view::test_support::{child_key, commit_rsx_tree, nth_child_snapshot};
use crate::view::{Element as HostElement, Text as HostText};

const WORDS: &str = "some words that are wider than the box around them";

/// The box in a parent of this width, and what is in the box.
fn boxes(parent: f32, content: RsxNode) -> (BoxModelSnapshot, BoxModelSnapshot) {
    let tree = rsx! {
        <HostElement style={{
            width: Length::px(parent),
            height: Length::px(300.0),
            layout: Layout::flow().column().no_wrap(),
        }}>
            {content}
        </HostElement>
    };
    let mut arena = NodeArena::new();
    let root = commit_rsx_tree(&mut arena, &tree)[0];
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
    let outer = child_key(&arena, root, 0);
    (
        nth_child_snapshot(&arena, root, 0),
        nth_child_snapshot(&arena, outer, 0),
    )
}

fn layouts() -> [Layout; 4] {
    [
        Layout::Inline,
        Layout::flow().row().no_wrap().into(),
        Layout::flow().column().no_wrap().into(),
        Layout::flex().row().into(),
    ]
}

#[test]
fn text_wraps_at_the_max_width_of_a_box_sized_by_its_content() {
    for layout in layouts() {
        let (outer, _) = boxes(
            400.0,
            rsx! {
                <HostElement style={{ layout: layout, max_width: Length::px(100.0) }}>
                    <HostText>{WORDS}</HostText>
                </HostElement>
            },
        );
        assert!(outer.width <= 100.0, "{layout:?}: {outer:?}");
        assert!(outer.height > 40.0, "{layout:?}: {outer:?}");
    }
}

#[test]
fn only_max_width_limits_a_positioned_box() {
    for layout in layouts() {
        let size = |max_width: Option<Length>| {
            boxes(
                32.0,
                rsx! {
                    <HostElement style={{
                        position: StylePosition::absolute(),
                        layout: layout,
                        max_width: max_width,
                    }}>
                        <HostText>{WORDS}</HostText>
                    </HostElement>
                },
            )
            .0
        };
        let free = size(None);
        assert!((200.0..600.0).contains(&free.width), "{layout:?}: {free:?}");
        assert!(free.height < 40.0, "{layout:?}: {free:?}");
        let limited = size(Some(Length::px(150.0)));
        assert!(
            (32.0..=150.0).contains(&limited.width),
            "{layout:?}: {limited:?}"
        );
        assert!(limited.height > free.height, "{layout:?}: {limited:?}");
    }
}

#[test]
fn content_of_a_positioned_box_without_a_limit_keeps_its_own_size() {
    let block = |grow: bool| {
        rsx! {
            <HostElement style={{
                width: if grow { None } else { Some(Length::percent(100.0)) },
                flex: grow.then(|| flex().grow(1.0)),
            }}>
                <HostElement style={{ width: Length::px(80.0), height: Length::px(20.0) }} />
            </HostElement>
        }
    };
    for grow in [false, true] {
        let (outer, inner) = boxes(
            32.0,
            rsx! {
                <HostElement style={{
                    position: StylePosition::absolute(),
                    layout: Layout::flex().row(),
                }}>
                    {block(grow)}
                </HostElement>
            },
        );
        assert_eq!((outer.width, inner.width), (80.0, 80.0), "grow: {grow}");
    }
}
