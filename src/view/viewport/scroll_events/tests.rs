use crate::app::{App, AppContext};
use crate::platform::{HeadlessBackend, PlatformServices};
use crate::style::{Layout, Length, ScrollDirection};
use crate::ui::{Binding, NodeRef, RsxNode, ScrollEvent, rsx};
use crate::view::{Element as Host, TextArea, viewport::Viewport};
use std::cell::RefCell;
use std::rc::Rc;

type Seen = Rc<RefCell<Vec<((f32, f32), (f32, f32), (f32, f32))>>>;

fn list(height: f32, node: &NodeRef, on_scroll: impl FnMut(&mut ScrollEvent) + 'static) -> RsxNode {
    rsx! {
        <Host node_ref={node.clone()} on_scroll={on_scroll} style={{
            width: Length::px(120.),
            height: Length::px(100.),
            layout: Layout::flow().column().no_wrap(),
            scroll_direction: ScrollDirection::Vertical,
        }}>
            <Host style={{width: Length::px(100.), height: Length::px(height)}}/>
        </Host>
    }
}

fn logged(height: f32, node: &NodeRef, seen: &Seen) -> RsxNode {
    let seen = seen.clone();
    list(height, node, move |event| {
        let own = event.meta.current_target();
        assert_eq!(own.scroll_offset(), event.offset);
        seen.borrow_mut()
            .push((event.offset, event.max_offset, event.view_size));
    })
}

fn lay_out(view: &mut Viewport) {
    let runtime = view.runtime.enter();
    view.run_layout_pass();
    view.scene.node_arena.observe_new_scroll_watches();
    view.run_node_commands_after_layout();
    drop(runtime);
}

fn deliver(view: &mut Viewport) {
    let runtime = view.runtime.enter();
    view.dispatch_scroll_events();
    drop(runtime);
}

#[test]
fn a_node_is_told_once_a_frame_where_it_ended_up() {
    let (node, seen) = (NodeRef::new(), Seen::default());
    let mut view = Viewport::new();
    view.set_size(200, 200);
    view.render_rsx(&logged(300., &node, &seen)).unwrap();
    lay_out(&mut view);
    deliver(&mut view);
    assert!(seen.borrow().is_empty(), "mounting is not a scroll");

    view.with_ui_runtime(|| {
        node.scroll_to(0., 30.);
        node.scroll_by(0., 15.);
    });
    lay_out(&mut view);
    deliver(&mut view);
    deliver(&mut view);
    assert_eq!(*seen.borrow(), [((0., 45.), (0., 200.), (120., 100.))]);

    // A new handler takes over from where the old one was told.
    let later = Seen::default();
    view.render_rsx(&logged(300., &node, &later)).unwrap();
    lay_out(&mut view);
    deliver(&mut view);
    assert!(later.borrow().is_empty());

    // Content too short for the offset scrolls it back.
    view.render_rsx(&logged(110., &node, &later)).unwrap();
    lay_out(&mut view);
    deliver(&mut view);
    assert_eq!(*later.borrow(), [((0., 10.), (0., 10.), (120., 100.))]);
}

struct Header {
    node: NodeRef,
    position: Binding<f32>,
    builds: Rc<RefCell<Vec<f32>>>,
}

impl App for Header {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let position = self.position.clone();
        self.builds.borrow_mut().push(position.snapshot().get());
        list(300., &self.node, move |event| position.set(event.offset.1))
    }
}

#[test]
fn state_set_by_the_handler_is_built_in_the_same_frame() {
    let builds = Rc::new(RefCell::new(Vec::new()));
    let node = NodeRef::new();
    let mut view = Viewport::new();
    view.set_size(200, 200);
    view.set_app(Box::new(Header {
        node: node.clone(),
        position: Binding::new(0.),
        builds: builds.clone(),
    }));
    let mut host = HeadlessBackend::default();
    let mut frame = |view: &mut Viewport| {
        view.render_frame(PlatformServices {
            clipboard: &mut host.clipboard,
            cursor: &mut host.cursor,
            redraw: &host.redraw,
        });
    };
    frame(&mut view);
    lay_out(&mut view);
    view.with_ui_runtime(|| node.scroll_to(0., 40.));
    lay_out(&mut view);
    frame(&mut view);
    assert_eq!(*builds.borrow(), [0., 40.]);
}

#[test]
fn a_text_area_is_told_where_the_caret_scrolled_its_text() {
    let seen = Seen::default();
    let node = NodeRef::new();
    let mut view = Viewport::new();
    view.set_size(200, 200);
    let log = seen.clone();
    view.render_rsx(&rsx! {
        <Host style={{
            width: Length::px(120.),
            height: Length::px(60.),
            layout: Layout::flow().column().no_wrap(),
        }}>
            <TextArea node_ref={node.clone()} multiline={true} content={"line\n".repeat(20)}
                on_scroll={move |event: &mut ScrollEvent| {
                    let own = event.meta.current_target();
                    assert_eq!(own.scroll_offset(), event.offset);
                    assert_eq!(own.max_scroll_offset(), event.max_offset);
                    log.borrow_mut()
                        .push((event.offset, event.max_offset, event.view_size));
                }}/>
        </Host>
    })
    .unwrap();
    lay_out(&mut view);
    deliver(&mut view);
    seen.borrow_mut().clear();

    for (at, top) in [(100, false), (0, true)] {
        view.with_ui_runtime(|| node.select_range(at, at));
        lay_out(&mut view);
        deliver(&mut view);
        lay_out(&mut view);
        deliver(&mut view);
        let told = seen.take();
        let [(offset, max, size)] = told[..] else {
            panic!("told {told:?}");
        };
        assert_eq!(offset.1, if top { 0. } else { max.1 });
        assert!(max.1 > 0.);
        assert_eq!(size, (120., 60.));
    }
}
