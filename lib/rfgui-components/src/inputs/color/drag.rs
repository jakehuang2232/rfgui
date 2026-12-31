//! Picking with the mouse or a finger, and showing what is picked.
use super::hsv::Point;
use rfgui::platform::PointerType;
use rfgui::style::{Border, BorderRadius, BoxShadow, Color, Length, Position};
use rfgui::ui::{
    Gesture, GestureHandler, GesturePhase, PointerButton, PointerCancelHandler,
    PointerDownHandlerProp, PointerMoveHandlerProp, PointerUpHandlerProp, RsxNode, on_pointer_down,
    on_pointer_move, on_pointer_up, rsx, use_state,
};
use rfgui::view::Element;
use std::cell::Cell;
use std::rc::Rc;

/// Of a handle, where its place does not ask for another size.
pub(super) const HANDLE_SIZE: f32 = 14.0;

/// Shows what is picked. `at` is from the center of a parent of this size.
pub(super) fn handle(parent: [f32; 2], at: Point, size: f32, color: Color) -> RsxNode {
    let [left, top] = [0, 1].map(|axis| parent[axis] / 2.0 + at[axis] - size / 2.0);
    rsx! {
        <Element style={{
            position: Position::absolute().left(Length::px(left)).top(Length::px(top)),
            width: Length::px(size),
            height: Length::px(size),
            border: Border::uniform(Length::px(2.0), &Color::rgb(255, 255, 255)),
            border_radius: BorderRadius::uniform(Length::percent(50.0)),
            background: color,
            // Seen on white as well.
            box_shadow: vec![BoxShadow::new().color(Color::rgba(0, 0, 0, 110)).spread(1.0)],
            ignore_pointer: true,
        }} />
    }
}

pub(super) struct Drag {
    pub down: Option<PointerDownHandlerProp>,
    pub moved: Option<PointerMoveHandlerProp>,
    pub up: Option<PointerUpHandlerProp>,
    pub cancel: PointerCancelHandler,
    pub gesture: Option<GestureHandler>,
}

/// Where an element is pressed.
#[derive(Clone, Copy)]
pub(super) struct Press {
    /// From the center of the element.
    pub point: Point,
    /// Whether this is where the drag starts.
    pub starts: bool,
}

/// Calls `pick` with where the element is pressed, and with where the pointer
/// goes from there. The first call returns whether there is something to drag.
/// When that is over, it calls `end`.
pub(super) fn use_drag(
    disabled: bool,
    pick: impl Fn(Press) -> bool + 'static,
    end: impl Fn() + 'static,
) -> Drag {
    let dragging = use_state(|| Rc::new(Cell::new(false))).get();
    let pick = Rc::new(pick);
    let stop: Rc<dyn Fn()> = {
        let dragging = dragging.clone();
        Rc::new(move || {
            if dragging.take() {
                end();
            }
        })
    };
    let from_center = |x: f32, y: f32, width: f32, height: f32| [x - width / 2.0, y - height / 2.0];
    let down = {
        let (dragging, pick) = (dragging.clone(), pick.clone());
        on_pointer_down(move |event| {
            if event.pointer.pointer_type == PointerType::Touch
                || event.pointer.button != Some(PointerButton::Left)
            {
                return;
            }
            let (x, y) = (event.pointer.local_x, event.pointer.local_y);
            let bounds = event.meta.current_target().bounds;
            let point = from_center(x, y, bounds.width, bounds.height);
            if pick(Press {
                point,
                starts: true,
            }) {
                dragging.set(true);
                event.meta.request_pointer_capture();
            }
            event.meta.stop_propagation();
        })
    };
    let moved = {
        let (dragging, pick) = (dragging.clone(), pick.clone());
        on_pointer_move(move |event| {
            if !dragging.get() || !event.pointer.buttons.left {
                return;
            }
            let (x, y) = (event.pointer.local_x, event.pointer.local_y);
            let bounds = event.meta.current_target().bounds;
            let point = from_center(x, y, bounds.width, bounds.height);
            pick(Press {
                point,
                starts: false,
            });
            event.meta.stop_propagation();
        })
    };
    let up = {
        let stop = stop.clone();
        on_pointer_up(move |event| {
            if event.pointer.pointer_type != PointerType::Touch {
                stop();
            }
        })
    };
    let cancel = {
        let stop = stop.clone();
        PointerCancelHandler::new(move |event| {
            if event.pointer.pointer_type != PointerType::Touch {
                stop();
            }
        })
    };
    let gesture = GestureHandler::new(move |event| {
        let bounds = event.meta.current_target().bounds;
        let (x, y) = (event.position.0 - bounds.x, event.position.1 - bounds.y);
        let point = from_center(x, y, bounds.width, bounds.height);
        match (event.gesture, event.phase) {
            (Gesture::Tap | Gesture::DoubleTap, GesturePhase::Recognized) => {
                dragging.set(pick(Press {
                    point,
                    starts: true,
                }));
                stop();
            }
            (Gesture::Pan { .. }, GesturePhase::Started) => {
                dragging.set(pick(Press {
                    point,
                    starts: true,
                }));
                if dragging.get() {
                    // What is around it does not scroll.
                    event.meta.prevent_default();
                }
            }
            (Gesture::Pan { .. }, GesturePhase::Changed) if dragging.get() => {
                pick(Press {
                    point,
                    starts: false,
                });
            }
            (Gesture::Pan { .. }, GesturePhase::Ended | GesturePhase::Cancelled) => stop(),
            _ => {}
        }
    });
    Drag {
        down: (!disabled).then_some(down),
        moved: (!disabled).then_some(moved),
        up: (!disabled).then_some(up),
        cancel,
        gesture: (!disabled).then_some(gesture),
    }
}
