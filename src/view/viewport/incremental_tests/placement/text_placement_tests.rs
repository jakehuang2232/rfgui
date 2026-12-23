use super::*;
use crate::style::{Align, CrossSize};
use crate::view::Text as HostText;

const LAYOUTS: usize = 5;

/// Two texts laid out one of several ways, below a box that pushes them
/// down in a scroller.
#[derive(Clone, Copy, Debug)]
struct Page {
    layout: usize,
    stretches: bool,
    width: f32,
    above: f32,
    scroll: f32,
}

impl Page {
    fn tree(self) -> RsxNode {
        let cross_size = if self.stretches {
            CrossSize::Stretch
        } else {
            CrossSize::Fit
        };
        let layout: Layout = match self.layout {
            0 => Layout::Inline,
            1 => Layout::flow().column().no_wrap().into(),
            2 => Layout::flow().row().wrap().into(),
            3 => Layout::flex()
                .row()
                .align(Align::Start)
                .cross_size(cross_size)
                .into(),
            _ => Layout::flex()
                .column()
                .align(Align::Center)
                .cross_size(cross_size)
                .into(),
        };
        rsx! {
            <HostElement style={{
                layout: Layout::flow().column().no_wrap(),
                width: Length::px(100.0),
                height: Length::px(50.0),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                <HostElement style={{ width: Length::px(80.0), height: Length::px(self.above) }} />
                <HostElement style={{ layout: layout, width: Length::px(self.width) }}>
                    <HostText key={0}>"wraps over a few lines when narrow"</HostText>
                    <HostText key={1}>"short"</HostText>
                </HostElement>
                <HostElement style={{ width: Length::px(80.0), height: Length::px(900.0) }} />
            </HostElement>
        }
    }

    /// Where the texts are and whether they render, once `viewport` shows
    /// this page.
    fn place_in(self, viewport: &mut Viewport) -> Vec<([f32; 4], bool)> {
        viewport.render_rsx(&self.tree()).expect("render");
        run_layout_for_test(viewport, 200.0, 200.0);
        let root = viewport.scene.ui_root_keys[0];
        let id = viewport
            .scene
            .node_arena
            .get(root)
            .unwrap()
            .element
            .stable_id();
        crate::view::viewport::dispatch::set_scroll_offset_by_id(
            &viewport.scene.node_arena,
            root,
            id,
            (0.0, self.scroll),
        );
        run_layout_for_test(viewport, 200.0, 200.0);
        let arena = &viewport.scene.node_arena;
        let texts = arena.children_of(arena.children_of(root)[1]);
        let boxes = texts.iter().map(|&text| {
            let text = arena.get(text).expect("text").element.box_model_snapshot();
            (
                [text.x, text.y, text.width, text.height],
                text.should_render,
            )
        });
        boxes.collect()
    }
}

/// A text skips placing again only where that would leave it as it is.
#[test]
fn texts_updated_in_place_are_placed_as_in_a_new_tree() {
    let mut updated = Viewport::new();
    updated.set_use_incremental_commit(true);
    let mut random = 0x2545_f491_u32;
    let mut next = |count: usize| {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        random as usize % count
    };
    let mut page = Page {
        layout: 0,
        stretches: false,
        width: 80.0,
        above: 10.0,
        scroll: 0.0,
    };
    let mut wrong = Vec::new();
    for _ in 0..400 {
        let last = page;
        match next(5) {
            0 => page.layout = next(LAYOUTS),
            1 => page.stretches = !page.stretches,
            2 => page.width = [40.0, 80.0, 300.0][next(3)],
            3 => page.above = [10.0, 20.0, 150.0, 400.0][next(4)],
            _ => page.scroll = [0.0, 100.0, 300.0][next(3)],
        }
        let boxes = page.place_in(&mut updated);
        let new = page.place_in(&mut Viewport::new());
        if boxes != new {
            wrong.push(format!("{last:?}\n -> {page:?}\n {boxes:?}\n {new:?}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong\n{}",
        wrong.len(),
        wrong[..wrong.len().min(6)].join("\n")
    );
}
