//! The documentation pages of the showcase: their outlines and links.
extern crate rfgui;
extern crate rfgui_components;

use rfgui::platform::{Key, Modifiers, WheelDeltaMode, WheelPhase};
use rfgui::ui::{KeyEventData, KeyLocation, PointerButton, RsxNode, rsx};
use rfgui::view::base_component::{BoxModelSnapshot, Text};
use rfgui::view::{NodeArena, NodeKey, Viewport};

#[path = "../bin/01_window/doc.rs"]
mod doc;
#[allow(dead_code)]
#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;
#[path = "../bin/01_window/inspector_panel.rs"]
mod inspector_panel;
#[path = "../bin/01_window/outline.rs"]
mod outline;
#[path = "../bin/01_window/page.rs"]
mod page;
#[path = "../bin/01_window/pages/mod.rs"]
mod pages;
#[path = "../bin/01_window/scene.rs"]
mod scene;
#[path = "../bin/01_window/search.rs"]
mod search;
#[path = "../bin/01_window/showcase.rs"]
mod showcase;
#[path = "../bin/01_window/sidebar.rs"]
mod sidebar;
#[path = "../bin/01_window/utils.rs"]
mod utils;
use page::Page;
use scene::MainScene;

const SIZE: [u32; 2] = [1280, 800];
/// Like a phone.
const NARROW: [u32; 2] = [360, 800];

/// The complete demo on one page, driven without a window.
struct Demo {
    gpu: gpu::Gpu,
    viewport: Viewport,
    size: [u32; 2],
    start: rfgui::time::Instant,
    frame: u64,
    page: Page,
    root: Option<RsxNode>,
}

impl Demo {
    fn open(page: Page) -> Result<Self, String> {
        Self::open_in(SIZE, page)
    }

    fn open_in(size: [u32; 2], page: Page) -> Result<Self, String> {
        let mut viewport = Viewport::new();
        viewport.set_size(size[0], size[1]);
        let mut demo = Self {
            gpu: gpu::Gpu::new()?,
            viewport,
            size,
            start: rfgui::time::Instant::now(),
            frame: 0,
            page,
            root: None,
        };
        demo.settle()?;
        Ok(demo)
    }

    /// Renders until what the last input changed is laid out.
    fn settle(&mut self) -> Result<(), String> {
        for _ in 0..3 {
            self.frame += 1;
            let now = self.start + std::time::Duration::from_secs(self.frame);
            rfgui::ui::run_due_timers(now);
            let dirty = self.viewport.with_ui_runtime(rfgui::ui::peek_state_dirty);
            if self.root.is_none() || dirty.needs_rebuild() {
                let page = self.page;
                self.root = Some(self.viewport.with_ui_runtime(|| {
                    rfgui::ui::render_root(|| rsx! { <MainScene initial_page={Some(page)} /> })
                }));
            }
            self.viewport.render_rsx_offscreen_for_test(
                self.root.as_ref().unwrap(),
                self.gpu.device.clone(),
                self.gpu.queue.clone(),
                self.size,
                1.0,
                now,
            )?;
        }
        Ok(())
    }

    /// Where every text that says `label` is on screen, in the order of the
    /// tree.
    fn labels(&self, label: &str) -> Vec<BoxModelSnapshot> {
        fn find(
            arena: &NodeArena,
            key: NodeKey,
            label: &str,
            scrolled: f32,
            found: &mut Vec<BoxModelSnapshot>,
        ) {
            let Some(node) = arena.get(key) else { return };
            let text = node.element.as_any().downcast_ref::<Text>();
            if text.is_some_and(|text| text.content() == label) {
                let mut bounds = node.element.box_model_snapshot();
                bounds.y -= scrolled;
                found.push(bounds);
            }
            let scrolled = scrolled + node.element.get_scroll_offset().1;
            drop(node);
            for key in arena.children_of(key) {
                find(arena, key, label, scrolled, found);
            }
        }
        let arena = self.viewport.node_arena();
        let mut found = Vec::new();
        for &key in arena.roots() {
            find(arena, key, label, 0.0, &mut found);
        }
        found
    }

    fn click(&mut self, at: BoxModelSnapshot) -> Result<(), String> {
        let viewport = &mut self.viewport;
        viewport.set_pointer_position_viewport(at.x + at.width / 2.0, at.y + at.height / 2.0);
        viewport.dispatch_pointer_move_event();
        viewport.set_pointer_button_pressed(PointerButton::Left, true);
        viewport.dispatch_pointer_down_event(PointerButton::Left);
        viewport.set_pointer_button_pressed(PointerButton::Left, false);
        viewport.dispatch_pointer_up_event(PointerButton::Left);
        assert!(viewport.dispatch_click_event(PointerButton::Left));
        self.settle()
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) -> Result<(), String> {
        self.viewport.dispatch_key_down_event(KeyEventData {
            key,
            characters: None,
            modifiers,
            repeat: false,
            is_composing: false,
            location: KeyLocation::from_key(key),
            timestamp: rfgui::time::Instant::now(),
        });
        self.settle()
    }
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn every_outline_entry_scrolls_to_its_section() -> Result<(), String> {
    for page in Page::in_order() {
        let outline = pages::outline_of(page);
        if outline.is_empty() {
            continue;
        }
        let mut demo = Demo::open(page)?;
        // Backwards, so that every click has to scroll.
        for title in outline.iter().rev() {
            let found = demo.labels(title);
            let [_, entry] = found[..] else {
                panic!("{page:?}: {title} needs one section and one entry");
            };
            demo.click(entry)?;
            let heading = demo.labels(title)[0];
            let visible = heading.y >= 0.0 && heading.y + heading.height <= SIZE[1] as f32;
            assert!(visible, "{page:?}: {title} is at {}", heading.y);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn the_next_links_lead_through_every_page() -> Result<(), String> {
    let pages = Page::in_order().collect::<Vec<_>>();
    let mut demo = Demo::open(pages[0])?;
    for next in &pages[1..] {
        demo.viewport.set_pointer_position_viewport(700.0, 400.0);
        demo.viewport.dispatch_pointer_move_event();
        // The first swipe may be for a list under the pointer.
        for _ in 0..2 {
            let (unit, phase) = (WheelDeltaMode::Pixel, WheelPhase::Began);
            (demo.viewport).dispatch_pointer_wheel_event_full(0.0, 100_000.0, unit, phase);
        }
        demo.settle()?;
        let link = *demo.labels(next.title()).last().unwrap();
        demo.click(link)?;
        assert_eq!(
            demo.labels(next.summary()).len(),
            1,
            "{next:?} did not open"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_search_leads_to_a_section() -> Result<(), String> {
    let mut demo = Demo::open(Page::Welcome)?;
    let primary = demo.viewport.default_shortcut().primary;
    demo.press(search::KEY, primary)?;
    demo.viewport
        .dispatch_text_input_event(String::from("from code"));
    demo.settle()?;
    // The page comes first, then its section.
    demo.press(Key::ArrowDown, Modifiers::empty())?;
    demo.press(Key::Enter, Modifiers::empty())?;
    assert_eq!(demo.labels(Page::Scrolling.summary()).len(), 1);
    let heading = demo.labels("Scrolling from code")[0];
    assert!((0.0..100.0).contains(&heading.y), "it is at {}", heading.y);
    assert_eq!(demo.labels("Getting Started").len(), 1, "the chapters");
    Ok(())
}

/// The texts that go past `right`, where an element around them ends and cuts
/// them off, unless they can be scrolled to.
fn cut_off(arena: &NodeArena, key: NodeKey, right: f32, found: &mut Vec<String>) {
    let Some(node) = arena.get(key) else { return };
    let bounds = node.element.box_model_snapshot();
    if !bounds.should_render || node.element.can_scroll_by(1.0, 0.0) {
        return;
    }
    let end = bounds.x + bounds.width;
    if let Some(text) = node.element.as_any().downcast_ref::<Text>()
        && end > right + 0.5
    {
        found.push(format!("{} by {}", text.content(), end - right));
    }
    drop(node);
    for key in arena.children_of(key) {
        cut_off(arena, key, right.min(end), found);
    }
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_narrow_window_shows_all_of_every_page() -> Result<(), String> {
    let mut found = Vec::new();
    // Positioning is about what gets cut off.
    let pages = Page::in_order().filter(|&page| page != Page::Positioning);
    for page in pages.chain([Page::Licenses]) {
        let demo = Demo::open_in(NARROW, page)?;
        let arena = demo.viewport.node_arena();
        let mut texts = Vec::new();
        for &root in arena.roots() {
            cut_off(arena, root, NARROW[0] as f32, &mut texts);
        }
        found.extend(texts.into_iter().map(|text| format!("{page:?}: {text}")));
    }
    assert!(found.is_empty(), "{found:#?}");
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_narrow_window_keeps_the_chapters_in_a_drawer() -> Result<(), String> {
    let mut demo = Demo::open_in(NARROW, Page::Welcome)?;
    let chapters = |demo: &Demo| demo.labels("Getting Started").len();
    assert_eq!(chapters(&demo), 0);
    // The shortcut opens the drawer for its field, and the page closes it.
    let primary = demo.viewport.default_shortcut().primary;
    demo.press(search::KEY, primary)?;
    assert_eq!(chapters(&demo), 1);
    demo.viewport
        .dispatch_text_input_event(String::from("from code"));
    demo.settle()?;
    demo.press(Key::Enter, Modifiers::empty())?;
    assert_eq!(demo.labels(Page::Scrolling.summary()).len(), 1);
    assert_eq!(chapters(&demo), 0);

    let menu = BoxModelSnapshot {
        x: 8.0,
        y: 4.0,
        width: 32.0,
        height: 32.0,
        ..demo.labels("RFGUI")[0]
    };
    demo.click(menu)?;
    assert_eq!(chapters(&demo), 1);
    demo.press(Key::Escape, Modifiers::empty())?;
    assert_eq!(chapters(&demo), 0);
    Ok(())
}
