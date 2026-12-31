use super::*;
use crate::platform::{
    PlatformPointerButton, PlatformPointerEvent, PlatformPointerEventKind as Pointer,
    PlatformWheelEvent, WheelDeltaMode, WheelPhase,
};
use crate::style::{ClipMode, Length, Position, Transform, Translate};
use crate::ui::{NodeRef, RsxNode, rsx};
use crate::view::{Element as Host, Image, ImageSource, Svg, SvgSource, Text, TextArea};
use std::{cell::RefCell, rc::Rc};

type Log = Rc<RefCell<Vec<&'static str>>>;

/// Over a picture: a label, its text, a child moved out of it by a transform
/// and one that is only clipped by the viewport.
const COVERED: [(f32, f32); 4] = [(12., 12.), (32., 32.), (112., 32.), (32., 152.)];

fn at(left: f32, top: f32) -> Position {
    Position::absolute()
        .left(Length::px(left))
        .top(Length::px(top))
}

fn viewer(log: &Log, below: &NodeRef, label: &NodeRef, ignored: Option<bool>) -> RsxNode {
    let say = |what: &'static str| {
        let log = log.clone();
        move || log.borrow_mut().push(what)
    };
    let (down, moved, click, wheel) = (say("down"), say("move"), say("click"), say("wheel"));
    let (enter, leave) = (say("enter"), say("leave"));
    let on_label = say("label");
    let size = Length::px(20.);
    rsx! {
        <Host style={{ width: Length::px(200.), height: Length::px(200.) }}>
            <Host
                node_ref={below.clone()}
                style={{ position: at(0., 0.), width: Length::px(200.), height: Length::px(200.), cursor: Cursor::Grab }}
                on_pointer_down={move |event: &mut crate::ui::PointerDownEvent| {
                    down();
                    event.meta.request_pointer_capture();
                }}
                on_pointer_move={move |_| moved()}
                on_click={move |_| click()}
                on_wheel={move |_| wheel()}
                on_pointer_enter={move |_| enter()}
                on_pointer_leave={move |_| leave()}
            />
            <Host
                node_ref={label.clone()}
                on_pointer_down={move |_| on_label()}
                style={{ position: at(10., 10.), width: Length::px(60.), height: Length::px(60.), ignore_pointer: ignored }}
            >
                <Host style={{ position: at(20., 20.), width: size, height: size }}>"125%"</Host>
                <Host style={{ position: at(0., 20.), width: size, height: size, transform: Transform::new([Translate::x(Length::px(100.))]) }} />
                <Host style={{ position: at(20., 140.).clip(ClipMode::Viewport), width: size, height: size, ignore_pointer: false }} />
            </Host>
        </Host>
    }
}

fn open(tree: &RsxNode) -> Viewport {
    let mut view = Viewport::new();
    view.set_size(200, 200);
    view.render_rsx(tree).unwrap();
    view
}

fn send(view: &mut Viewport, kinds: impl IntoIterator<Item = Pointer>) {
    for kind in kinds {
        view.dispatch_platform_pointer_event(&PlatformPointerEvent::mouse(kind));
    }
}

const LEFT: PlatformPointerButton = PlatformPointerButton::Left;

#[test]
fn everything_the_pointer_does_reaches_what_is_below() {
    let (log, below, label) = (Log::default(), NodeRef::new(), NodeRef::new());
    let mut view = open(&viewer(&log, &below, &label, Some(true)));
    for (x, y) in COVERED {
        log.borrow_mut().clear();
        send(&mut view, [Pointer::Move { x, y }, Pointer::Down(LEFT)]);
        assert!(view.pointer_capture_node_id().is_some());
        assert_eq!(view.resolve_cursor(), Cursor::Grab);
        send(&mut view, [Pointer::Move { x: x + 1., y }]);
        send(&mut view, [Pointer::Up(LEFT), Pointer::Click(LEFT)]);
        view.dispatch_platform_wheel_event(&PlatformWheelEvent {
            position: (x, y),
            delta_x: 0.,
            delta_y: 10.,
            phase: WheelPhase::Changed,
            delta_mode: WheelDeltaMode::Pixel,
            modifiers: Default::default(),
            timestamp: Instant::now(),
        });
        let log = log.borrow();
        let log = log.iter().filter(|&&what| what != "enter");
        let expected = ["move", "down", "move", "click", "wheel"];
        assert_eq!(log.copied().collect::<Vec<_>>(), expected, "at {x}, {y}");
    }

    // Without it, the label and all it shows are in the way.
    view.render_rsx(&viewer(&log, &below, &label, None))
        .unwrap();
    for (x, y) in COVERED {
        log.borrow_mut().clear();
        send(&mut view, [Pointer::Move { x, y }, Pointer::Down(LEFT)]);
        assert_eq!(log.borrow().last(), Some(&"label"), "at {x}, {y}");
        send(&mut view, [Pointer::Up(LEFT)]);
    }
}

#[test]
fn a_change_counts_from_the_next_event_and_keeps_the_element() {
    let (log, below, label) = (Log::default(), NodeRef::new(), NodeRef::new());
    let (x, y) = COVERED[0];
    let mut view = open(&viewer(&log, &below, &label, Some(false)));
    send(&mut view, [Pointer::Move { x, y }]);
    let node = view.node_arena().resolve_node_ref(&label);
    assert_eq!(view.hovered_node_id(), node);

    for ignored in [Some(true), None, Some(true)] {
        log.borrow_mut().clear();
        view.render_rsx(&viewer(&log, &below, &label, ignored))
            .unwrap();
        let target = if ignored.is_some() { &below } else { &label };
        assert_eq!(view.node_arena().resolve_node_ref(&label), node);
        let target = view.node_arena().resolve_node_ref(target);
        assert_eq!(view.hovered_node_id(), target);
        send(&mut view, [Pointer::Down(LEFT), Pointer::Up(LEFT)]);
        let pressed = if ignored.is_some() { "down" } else { "label" };
        assert!(log.borrow().contains(&pressed), "{:?}", log.borrow());
    }
}

#[test]
fn every_host_lets_the_pointer_through() {
    let host = |ignored: bool| {
        let pixels = ImageSource::Rgba {
            width: 1,
            height: 1,
            pixels: std::sync::Arc::from([255_u8; 4].as_slice()),
        };
        let svg = SvgSource::Content(r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#.into());
        let size = Length::px(30.);
        rsx! {
            <Host style={{ layout: crate::style::Layout::flow().column() }}>
                <Image source={pixels} style={{ width: size, height: size, ignore_pointer: ignored }} />
                <Svg source={svg} style={{ width: size, height: size, ignore_pointer: ignored }} />
                <TextArea content="text" style={{ ignore_pointer: ignored }} />
                <Text style={{ ignore_pointer: ignored }}>"text"</Text>
            </Host>
        }
    };
    let mut view = open(&host(false));
    let root = view.scene.ui_root_keys[0];
    let children = view.node_arena().children_of(root);
    assert_eq!(children.len(), 4);
    for ignored in [false, true, false] {
        view.render_rsx(&host(ignored)).unwrap();
        for &child in &children {
            let bounds = (view.node_arena().get(child).unwrap().element).box_model_snapshot();
            let hit = crate::view::base_component::hit_test(
                view.node_arena(),
                root,
                bounds.x + 5.,
                bounds.y + 5.,
            );
            assert_eq!(hit, Some(if ignored { root } else { child }));
        }
    }
}
