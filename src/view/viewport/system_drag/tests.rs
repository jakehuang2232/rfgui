use super::*;
use crate::platform::{PlatformPointerEventKind as Kind, RecordingPlatform};
use crate::style::{Layout, Length};
use crate::ui::{DragEndEvent, DragLeaveEvent, DragOverEvent, DropEvent, PointerDownEvent, rsx};
use crate::view::Element as Host;
use std::{cell::RefCell, rc::Rc};

type Log = Rc<RefCell<Vec<String>>>;

/// Drag from the left half of a window of 100 by 50 to the right one.
fn window(payload: Vec<DragPayload>, carries: bool) -> (Viewport, Log) {
    let log = Log::default();
    let write = |name: &'static str| {
        let log = log.clone();
        move |rest: String| log.borrow_mut().push(format!("{name}{rest}"))
    };
    let (ended, over, left, dropped) =
        (write("end "), write("over"), write("leave"), write("drop "));
    let half = || (Length::px(50.), Length::px(50.));
    let ((w, h), (w2, h2)) = (half(), half());
    let mut view = Viewport::with_platform(RecordingPlatform {
        carries_drags: carries,
        ..Default::default()
    });
    view.set_size(100, 50);
    view.render_rsx(&rsx! {
        <Host style={{ layout: Layout::flow().row() }}>
            <Host
                style={{ width: w, height: h }}
                on_pointer_down={move |event: &mut PointerDownEvent| {
                    let id = event.meta.current_target_id();
                    event.viewport.start_drag(id, payload.clone(), DragEffect::Copy);
                }}
                on_drag_end={move |event: &mut DragEndEvent| ended(format!("{:?}", event.effect))}
            />
            <Host
                style={{ width: w2, height: h2 }}
                on_drag_over={move |event: &mut DragOverEvent| {
                    over(String::new());
                    event.accept(DragEffect::Copy);
                }}
                on_drag_leave={move |_: &mut DragLeaveEvent| left(String::new())}
                on_drop={move |event: &mut DropEvent| dropped(event.data.text().unwrap_or_default())}
            />
        </Host>
    })
    .unwrap();
    view.run_layout_pass();
    pointer(&mut view, Kind::Move { x: 10., y: 10. });
    pointer(&mut view, Kind::Down(PointerButton::Left));
    (view, log)
}

fn pointer(view: &mut Viewport, kind: Kind) {
    view.dispatch_app_pointer(&PlatformPointerEvent {
        kind,
        pointer_id: 0,
        pointer_type: PointerType::Mouse,
        pressure: 0.5,
    });
    view.deliver_pointer_move();
    view.flush_platform();
}

fn asked(view: &mut Viewport) -> usize {
    view.platform_mut::<RecordingPlatform>()
        .unwrap()
        .drags
        .len()
}

const TEXT: fn() -> Vec<DragPayload> = || vec![DragPayload::Text("hi".into())];
const OUT: Kind = Kind::Move { x: 120., y: 10. };
const RIGHT: Kind = Kind::Move { x: 60., y: 10. };

#[test]
fn the_system_carries_a_drag_from_the_edge_of_the_window() {
    let (mut view, log) = window(TEXT(), true);
    pointer(&mut view, RIGHT);
    assert_eq!(asked(&mut view), 0);
    pointer(&mut view, OUT);
    assert_eq!(asked(&mut view), 1);
    assert_eq!(*log.borrow(), ["over", "leave"]);
    assert!(!view.is_pointer_button_pressed(PointerButton::Left));

    // Neither the pointer nor another window that takes the focus ends it.
    pointer(&mut view, Kind::Up(PointerButton::Left));
    view.set_host_focus(false);
    assert!(view.is_dragging());

    log.borrow_mut().clear();
    let position = (60., 10.);
    let copy = Some(DragEffect::Copy);
    assert_eq!(
        view.dispatch_app_drag(PlatformDrag::Over { position }),
        copy
    );
    assert_eq!(view.dispatch_app_drag(PlatformDrag::Leave), None);
    assert_eq!(
        view.dispatch_app_drag(PlatformDrag::Drop { position }),
        copy
    );
    view.dispatch_app_drag(PlatformDrag::Ended { effect: copy });
    assert_eq!(
        *log.borrow(),
        ["over", "leave", "over", "drop hi", "end Some(Copy)"]
    );
    assert!(!view.is_dragging());
}

#[test]
fn a_drag_that_the_system_gives_back_goes_on() {
    let (mut view, log) = window(TEXT(), true);
    pointer(&mut view, OUT);
    view.dispatch_app_drag(PlatformDrag::Returned);
    pointer(&mut view, OUT);
    assert_eq!(asked(&mut view), 2);
    view.dispatch_app_drag(PlatformDrag::Returned);
    pointer(&mut view, RIGHT);
    pointer(&mut view, Kind::Up(PointerButton::Left));
    assert_eq!(log.borrow().last().unwrap(), "end Some(Copy)");
    assert!(!view.is_dragging());
}

#[test]
fn a_drag_that_the_system_does_not_take_stays() {
    // Custom data means nothing to other apps, so nobody is asked.
    let custom = DragPayload::Custom {
        mime: "application/json".into(),
        bytes: vec![],
    };
    for (payload, times) in [(TEXT(), 1), (vec![custom], 0), (vec![], 0)] {
        let (mut view, log) = window(payload, false);
        pointer(&mut view, OUT);
        pointer(&mut view, Kind::Move { x: 130., y: 10. });
        assert_eq!(asked(&mut view), times);
        assert_eq!(view.dispatch_app_drag(PlatformDrag::Returned), None);
        pointer(&mut view, Kind::Up(PointerButton::Left));
        assert_eq!(*log.borrow(), ["end None"]);
    }
}

#[test]
fn everything_that_a_drag_leaves_hears_of_it() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let page = |inner: usize| {
        let side = || Length::px(50.);
        let left = |name: &'static str| {
            let log = log.clone();
            move |_: &mut DragLeaveEvent| log.borrow_mut().push(name)
        };
        let (outer, first, second) = (left("outer"), left("first"), left("second"));
        rsx! {
            <Host>
                <Host
                    style={{ layout: Layout::flow().row(), width: Length::px(100.), height: side() }}
                    on_drag_over={|event: &mut DragOverEvent| event.accept(DragEffect::Copy)}
                    on_drag_leave={outer}
                >
                    <Host key={inner} style={{ width: side(), height: side() }} on_drag_leave={first} />
                    <Host style={{ width: side(), height: side() }} on_drag_leave={second} />
                </Host>
            </Host>
        }
    };
    let mut view = Viewport::with_platform(RecordingPlatform::default());
    view.set_size(200, 50);
    view.render_rsx(&page(0)).unwrap();
    view.run_layout_pass();
    let over = |view: &mut Viewport, x| {
        let mut data = crate::ui::DataTransfer::with_items(TEXT());
        data.set_effect_allowed(DragEffect::All);
        view.incoming_drag((x, 10.), data, false)
    };
    assert_eq!(over(&mut view, 10.), Some(DragEffect::Copy));
    over(&mut view, 60.);
    assert_eq!(log.take(), ["first"]);
    over(&mut view, 150.);
    assert_eq!(log.take(), ["second", "outer"]);

    // What the drag is over may be replaced meanwhile.
    over(&mut view, 10.);
    view.render_rsx(&page(1)).unwrap();
    view.run_layout_pass();
    view.leave_incoming_drag();
    assert_eq!(log.take(), ["outer"]);
}
