use super::*;
use crate::app::{App, AppContext};
use crate::platform::{
    Key, PlatformKeyEvent, PlatformPointerEvent, PlatformPointerEventKind as Kind,
    PlatformWheelEvent, RecordingPlatform, WheelDeltaMode, WheelPhase,
};
use crate::style::{Layout, Length, ScrollDirection};
use crate::ui::{ClickEvent, NodeRef, PointerDownEvent, RsxNode, rsx};
use crate::view::Element;
use std::{cell::Cell, rc::Rc};

/// What the content of the page does with a press and a click.
#[derive(Clone, Default)]
struct Log {
    presses: Rc<Cell<u32>>,
    clicks: Rc<Cell<u32>>,
    takes_presses: Rc<Cell<bool>>,
}

/// 160 by 100, scrolling both ways, with a vertical list of 140 by 60 at its
/// top left.
struct Page {
    log: Log,
    outer: NodeRef,
    inner: NodeRef,
}

impl App for Page {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let Log {
            presses,
            clicks,
            takes_presses,
        } = self.log.clone();
        rsx! {
            <Element
                node_ref={self.outer.clone()}
                on_pointer_down={move |event: &mut PointerDownEvent| {
                    presses.set(presses.get() + 1);
                    if takes_presses.get() {
                        event.meta.prevent_default();
                    }
                }}
                style={{width: Length::px(160.), height: Length::px(100.), layout: Layout::flow().column(), scroll_direction: ScrollDirection::Both}}
            >
                <Element style={{width: Length::px(9000.), layout: Layout::flow().column()}}>
                    <Element node_ref={self.inner.clone()} style={{width: Length::px(140.), height: Length::px(60.), layout: Layout::flow().column(), scroll_direction: ScrollDirection::Vertical}}>
                        <Element
                            on_click={move |_: &mut ClickEvent| clicks.set(clicks.get() + 1)}
                            style={{width: Length::px(120.), height: Length::px(9000.)}}
                        />
                    </Element>
                    <Element style={{width: Length::px(200.), height: Length::px(9000.)}}/>
                </Element>
            </Element>
        }
    }
}

struct Fixture {
    view: Viewport,
    log: Log,
    outer: NodeId,
    inner: NodeId,
    now: Instant,
}

impl Fixture {
    fn new() -> Self {
        let mut view = Viewport::with_platform(RecordingPlatform::default());
        view.set_size(300, 200);
        let log = Log::default();
        let (outer, inner) = (NodeRef::new(), NodeRef::new());
        view.set_app(Box::new(Page {
            log: log.clone(),
            outer: outer.clone(),
            inner: inner.clone(),
        }));
        view.render_frame();
        view.run_layout_pass();
        let key = |node: &NodeRef| view.node_arena().resolve_node_ref(node).unwrap();
        let (outer, inner) = (key(&outer), key(&inner));
        Self {
            view,
            log,
            outer,
            inner,
            now: Instant::now(),
        }
    }

    fn send(&mut self, kind: Kind, pointer_type: PointerType) {
        self.view.dispatch_app_pointer(&PlatformPointerEvent {
            kind,
            pointer_id: 0,
            pointer_type,
            pressure: 0.,
        });
        self.view.deliver_pointer_move();
    }

    fn point(&mut self, x: f32, y: f32) {
        self.send(Kind::Move { x, y }, PointerType::Mouse);
    }

    fn press(&mut self, button: PointerButton) {
        self.send(Kind::Down(button), PointerType::Mouse);
    }

    fn release(&mut self, button: PointerButton) {
        self.send(Kind::Up(button), PointerType::Mouse);
    }

    /// A click of the middle button, from which the content scrolls on.
    fn start(&mut self) {
        self.point(50., 30.);
        self.press(PointerButton::Middle);
        self.release(PointerButton::Middle);
        assert!(self.view.is_autoscrolling());
    }

    fn pass(&mut self, millis: u64) {
        self.now += Duration::from_millis(millis);
        self.view.tick_gestures(self.now);
    }

    /// Of the outer container across and of the list down.
    fn offsets(&self) -> [f32; 2] {
        let offset = |key| {
            let arena = self.view.node_arena();
            arena.get(key).unwrap().element.get_scroll_offset()
        };
        assert_eq!(offset(self.outer).1, 0.);
        [offset(self.outer).0, offset(self.inner).1]
    }

    fn cursor(&self) -> Cursor {
        self.view.resolve_cursor()
    }
}

#[test]
fn content_scrolls_faster_the_further_the_pointer_is_from_the_mark() {
    let mut page = Fixture::new();
    page.start();
    assert_eq!(page.cursor(), Cursor::AllScroll);
    // Nothing happens beside the mark, and no frame is asked for.
    page.point(60., 40.);
    page.pass(0);
    page.pass(16);
    assert_eq!(page.offsets(), [0., 0.]);
    let request = page.view.autoscroll_frame_request();
    assert_eq!(request, AnimationFrameRequest::None);

    // Each axis has its own speed, and scrolls the container under the mark
    // that can go that way.
    page.point(150., 90.);
    page.pass(0);
    let request = page.view.autoscroll_frame_request();
    assert_eq!(request, AnimationFrameRequest::NextFrame);
    page.pass(100);
    let [x, y] = page.offsets();
    assert!((x - speed(100.) / 10.).abs() < 0.01, "{x}");
    assert!((y - speed(60.) / 10.).abs() < 0.01, "{y}");
    assert!(x > 2. * y);

    // It goes on where the pointer left the window, and turns around.
    page.view.pointer_left_viewport();
    page.pass(100);
    assert!(page.offsets()[0] > x);
    page.point(-200., 30.);
    page.pass(100);
    page.pass(100);
    page.pass(100);
    assert_eq!(page.offsets()[0], 0.);
    // Both are where they end, so there is nothing to draw.
    page.pass(100);
    let request = page.view.autoscroll_frame_request();
    assert_eq!(request, AnimationFrameRequest::None);
}

#[test]
fn the_press_that_ends_it_does_nothing_else() {
    let mut page = Fixture::new();
    page.start();
    // The middle click itself is one like any other.
    assert_eq!((page.log.presses.get(), page.log.clicks.get()), (1, 1));
    for button in [PointerButton::Left, PointerButton::Middle] {
        page.press(button);
        assert!(!page.view.is_autoscrolling());
        page.release(button);
        assert_eq!((page.log.presses.get(), page.log.clicks.get()), (1, 1));
        assert_ne!(page.cursor(), Cursor::AllScroll);
        // The next one counts again.
        page.press(PointerButton::Left);
        page.release(PointerButton::Left);
        assert_eq!(page.log.presses.take(), 2);
        assert_eq!(page.log.clicks.take(), 2);
        page.start();
    }
}

#[test]
fn a_drag_ends_with_the_release_and_is_no_click() {
    let mut page = Fixture::new();
    page.point(50., 30.);
    page.press(PointerButton::Middle);
    page.point(50., 50.);
    page.pass(0);
    page.pass(100);
    assert!(page.offsets()[1] > 0.);
    page.point(50., 32.);
    page.release(PointerButton::Middle);
    assert!(!page.view.is_autoscrolling());
    assert_eq!(page.log.clicks.get(), 0);
}

#[test]
fn it_starts_only_from_a_free_press_on_something_that_scrolls() {
    let mut page = Fixture::new();
    let press = |page: &mut Fixture, x, kind| {
        page.send(Kind::Move { x, y: 30. }, kind);
        page.send(Kind::Down(PointerButton::Middle), kind);
        let started = page.view.is_autoscrolling();
        page.send(Kind::Up(PointerButton::Middle), kind);
        page.view.end_autoscroll();
        started
    };
    assert!(press(&mut page, 50., PointerType::Mouse));
    assert!(!press(&mut page, 50., PointerType::Touch));
    // Beside everything.
    assert!(!press(&mut page, 250., PointerType::Mouse));
    page.log.takes_presses.set(true);
    assert!(!press(&mut page, 50., PointerType::Mouse));
    page.log.takes_presses.set(false);
    page.view.set_gesture_config(GestureConfig {
        autoscroll: false,
        ..page.view.gesture_config()
    });
    assert!(!press(&mut page, 50., PointerType::Mouse));
}

#[test]
fn keys_the_wheel_and_leaving_the_window_end_it() {
    let mut page = Fixture::new();
    let key = |key| PlatformKeyEvent {
        key,
        characters: None,
        modifiers: Modifiers::empty(),
        repeat: false,
        is_composing: false,
        timestamp: Instant::now(),
        pressed: true,
    };
    for (pressed, is_taken) in [(Key::Escape, true), (Key::KeyA, false)] {
        page.start();
        let outcome = page.view.dispatch_app_key(&key(pressed), None);
        assert_eq!(outcome.handled, is_taken, "{pressed:?}");
        assert!(!page.view.is_autoscrolling());
    }
    let wheel = |phase| PlatformWheelEvent {
        position: (50., 30.),
        delta_x: 0.,
        delta_y: 5.,
        phase,
        delta_mode: WheelDeltaMode::Pixel,
        modifiers: Modifiers::empty(),
        timestamp: Instant::now(),
    };
    page.start();
    page.view.dispatch_app_wheel(&wheel(WheelPhase::Momentum));
    assert!(page.view.is_autoscrolling());
    page.view.dispatch_app_wheel(&wheel(WheelPhase::Changed));
    assert!(!page.view.is_autoscrolling());
    page.start();
    page.view.set_host_focus(false);
    assert!(!page.view.is_autoscrolling());
}

#[test]
fn the_mark_shows_without_taking_the_pointer() {
    let mut page = Fixture::new();
    let roots = page.view.scene.ui_root_keys.clone();
    page.point(50., 30.);
    let hovered = page.view.input_state.hovered_node_id;
    page.press(PointerButton::Middle);
    page.view.render_frame();
    page.view.run_layout_pass();
    let shown = page.view.scene.ui_root_keys.clone();
    assert_eq!(shown[..roots.len()], roots);
    let mark = page.view.node_arena().get(shown[roots.len()]).unwrap();
    let bounds = mark.element.box_model_snapshot();
    drop(mark);
    assert_eq!((bounds.x, bounds.y, bounds.width), (36., 16., 28.));

    page.point(51., 30.);
    assert_eq!(page.view.input_state.hovered_node_id, hovered);
    page.release(PointerButton::Middle);
    assert_eq!(page.log.clicks.get(), 1);
    page.press(PointerButton::Left);
    page.view.render_frame();
    assert_eq!(page.view.scene.ui_root_keys, roots);
}
