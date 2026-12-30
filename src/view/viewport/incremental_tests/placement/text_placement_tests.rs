use super::*;
use crate::style::{Align, CrossSize};
use crate::ui::Rect;
use crate::view::layout::{CustomLayout, LayoutChildren, LayoutPolicy, LayoutSpace, Size};
use crate::view::{Text as HostText, TextArea as HostTextArea};

const LAYOUTS: usize = 6;

/// Stacks its children, as wide as it is or else at their measured size.
#[derive(Clone, Copy, PartialEq)]
struct Rows {
    fills: bool,
}

impl LayoutPolicy for Rows {
    type Cache = ();

    fn measure(&self, children: &mut LayoutChildren<'_>, space: LayoutSpace, _: &mut ()) -> Size {
        let mut size = Size::ZERO;
        for child in children.iter() {
            let measured = child.measure(space.child_space());
            size.width = size.width.max(measured.width);
            size.height += measured.height;
        }
        size
    }

    fn place(&self, children: &mut LayoutChildren<'_>, bounds: Size, _: &mut ()) {
        let mut y = 0.0;
        for child in children.iter() {
            let height = child.size().height;
            if self.fills {
                child.place(Rect {
                    x: 0.0,
                    y,
                    width: bounds.width,
                    height,
                });
            } else {
                child.place_at(5.0, y);
            }
            y += height;
        }
    }
}

/// Two texts, a box and a text area laid out one of several ways, below a box that pushes them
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
            4 => Layout::flex()
                .column()
                .align(Align::Center)
                .cross_size(cross_size)
                .into(),
            _ => Layout::Inline,
        };
        let fills = self.stretches;
        let custom = (self.layout == 5).then(|| CustomLayout::new(Rows { fills }));
        rsx! {
            <HostElement style={{
                layout: Layout::flow().column().no_wrap(),
                width: Length::px(100.0),
                height: Length::px(50.0),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                <HostElement style={{ width: Length::px(80.0), height: Length::px(self.above) }} />
                <HostElement custom_layout={custom} style={{ layout: layout, width: Length::px(self.width) }}>
                    <HostText key={0}>"wraps over a few lines when narrow"</HostText>
                    <HostText key={1}>"short"</HostText>
                    <HostElement key={2}>
                        <HostElement style={{ width: Length::px(20.0), height: Length::px(5.0) }} />
                    </HostElement>
                    <HostTextArea key={3} content={"typed text that wraps when narrow"} />
                </HostElement>
                <HostElement style={{ width: Length::px(80.0), height: Length::px(900.0) }} />
            </HostElement>
        }
    }

    /// Where its children are and whether they render, once `viewport` shows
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
        let children = arena.children_of(arena.children_of(root)[1]);
        let boxes = children.iter().map(|&child| {
            let child = arena
                .get(child)
                .expect("child")
                .element
                .box_model_snapshot();
            (
                [child.x, child.y, child.width, child.height],
                child.should_render,
            )
        });
        boxes.collect()
    }
}

/// A child skips placing again only where that would leave it as it is, and
/// keeps nothing an earlier layout gave it.
#[test]
fn children_updated_in_place_are_placed_as_in_a_new_tree() {
    let mut updated = Viewport::without_frames_for_test();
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
        let new = page.place_in(&mut Viewport::without_frames_for_test());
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
