//! What a scroll container holds stays in place when there is nothing left to
//! scroll, or when the container is off the viewport.

use super::super::Viewport;
use crate::style::{Layout, Length, ScrollDirection};
use crate::time::{Duration, Instant};
use crate::ui::{RsxNode, rsx};
use crate::view::Element as HostElement;
use crate::view::node_arena::NodeKey;

#[derive(Clone, Copy)]
struct List {
    content: f32,
    direction: ScrollDirection,
}

/// A page that scrolls, with a list of 100 pixels at its top.
fn page(list: List) -> RsxNode {
    rsx! {
        <HostElement style={{
            width: Length::px(200.0),
            height: Length::px(200.0),
            layout: Layout::flow().column().no_wrap(),
            scroll_direction: ScrollDirection::Vertical,
        }}>
            <HostElement style={{
                width: Length::px(100.0),
                height: Length::px(100.0),
                layout: Layout::flow().column().no_wrap(),
                scroll_direction: list.direction,
            }}>
                <HostElement style={{ width: Length::px(50.0), height: Length::px(list.content) }} />
            </HostElement>
            <HostElement style={{ width: Length::px(50.0), height: Length::px(1000.0) }} />
        </HostElement>
    }
}

struct Stage {
    viewport: Viewport,
    start: Instant,
    frames: u32,
}

impl Stage {
    /// Draws `frames` frames, 16 ms apart.
    fn show(&mut self, list: List, frames: u32) {
        for _ in 0..frames {
            self.frames += 1;
            let elapsed = Duration::from_millis(16) * self.frames;
            let viewport = &mut self.viewport;
            viewport
                .render_rsx_at(&page(list), self.start + elapsed, None)
                .expect("render");
            viewport.run_layout_pass();
            let transitions = viewport.run_post_layout_transitions(0.016, elapsed.as_secs_f64());
            if transitions.relayout_required {
                viewport.run_layout_pass();
            }
            viewport.sync_compositor_property_trees();
        }
    }

    /// The page, the list and the content of the list.
    fn keys(&self) -> [NodeKey; 3] {
        let page = self.viewport.scene.ui_root_keys[0];
        let list = self.viewport.scene.node_arena.children_of(page)[0];
        [
            page,
            list,
            self.viewport.scene.node_arena.children_of(list)[0],
        ]
    }

    fn wheel(&mut self, y: f32, delta: f32) {
        self.viewport.set_pointer_position_viewport(20.0, y);
        self.viewport.dispatch_pointer_move_event();
        assert!(self.viewport.dispatch_pointer_wheel_event(0.0, delta));
    }

    /// How far the list is scrolled, once each node has a place to be drawn.
    fn scrolled(&self) -> f32 {
        let trees = &self.viewport.compositor.property_trees;
        assert_eq!(trees.validation_errors, []);
        for (key, position) in trees.layout_positions.iter() {
            let scroll = position.reference_scroll;
            assert!(
                scroll.is_none_or(|id| trees.scrolls.contains_key(&id)),
                "{key:?} is placed by {scroll:?}, which is not there"
            );
        }
        let [_, list, _] = self.keys();
        let list = self.viewport.scene.node_arena.get(list).expect("list");
        list.element.get_scroll_offset().1
    }
}

const LONG: List = List {
    content: 300.0,
    direction: ScrollDirection::Vertical,
};

/// The list after a scroll to its end began `frames` frames ago.
fn scrolled_list(frames: u32) -> Stage {
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_size(200, 200);
    let mut stage = Stage {
        viewport,
        start: Instant::now(),
        frames: 0,
    };
    stage.show(LONG, 2);
    stage.wheel(20.0, 200.0);
    stage.show(LONG, frames);
    assert!(stage.scrolled() > 0.0);
    stage
}

#[test]
fn a_list_with_nothing_left_to_scroll_shows_its_content() {
    let changes = [
        List {
            content: 100.0,
            ..LONG
        },
        // Less than what counts as too much for the list.
        List {
            content: 100.005,
            ..LONG
        },
        List {
            direction: ScrollDirection::None,
            ..LONG
        },
    ];
    // While the scroll is on its way, and when it is over.
    for frames in [3, 60] {
        for (index, change) in changes.into_iter().enumerate() {
            let mut stage = scrolled_list(frames);
            for _ in 0..60 {
                stage.show(change, 1);
                let scrolled = stage.scrolled();
                assert!(
                    (0.0..0.01).contains(&scrolled),
                    "change {index} after {frames} frames: scrolled by {scrolled}"
                );
            }
        }
    }
}

#[test]
fn a_list_off_the_viewport_stays_scrolled() {
    let mut stage = scrolled_list(60);
    let scrolled = stage.scrolled();
    stage.wheel(150.0, 900.0);
    for _ in 0..60 {
        stage.show(LONG, 1);
        assert_eq!(stage.scrolled(), scrolled);
    }
    let [_, _, content] = stage.keys();
    let [_, y] = stage.viewport.scene.node_arena.viewport_offset(content);
    assert_eq!(y, -900.0 - scrolled);
}
