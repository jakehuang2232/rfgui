use rfgui::platform::{PointerType, WindowCommand};
use rfgui::ui::{
    PointerButton, PointerCancelEvent, RsxNode, component, on_pointer_down, on_pointer_move,
    on_pointer_up, rsx, use_state,
};
use rfgui::view::{Element, ElementStylePropSchema};
use std::cell::Cell;
use std::rc::Rc;

/// How far a press may stray before it moves the window, in logical pixels.
const SLOP: f32 = 3.;

/// The title bar of a window that opens without one, see
/// [`AppConfig::decorations`](rfgui::app::AppConfig::decorations). Dragging it
/// moves the window, and a double-click does what the system does on a title
/// bar. Controls inside keep their presses.
///
/// `style` styles the bar's own box, which has no height by itself.
#[component]
pub fn TitleBar(style: &Option<ElementStylePropSchema>, children: Vec<RsxNode>) -> RsxNode {
    // Moving starts with the first move, not with the press, because the
    // system then takes the pointer and there would be no double-click.
    let press = use_state(|| Rc::new(Cell::new(None::<(f32, f32)>))).get();
    let down = on_pointer_down({
        let press = press.clone();
        move |event| {
            press.set(None);
            if event.pointer.button != Some(PointerButton::Left)
                || event.pointer.pointer_type == PointerType::Touch
            {
                return;
            }
            let bar = event.meta.current_target_id();
            let taken = event.meta.target().closest(|node| {
                let state = node.state();
                node.id == bar || state.focusable || state.disabled
            });
            if taken.is_none_or(|node| node.id != bar) {
                return;
            }
            if event.click_count.is_multiple_of(2) {
                (event.viewport).window_command(WindowCommand::TitleBarDoubleClick);
            } else {
                press.set(Some((event.pointer.viewport_x, event.pointer.viewport_y)));
                event.meta.request_pointer_capture();
            }
        }
    });
    let moved = on_pointer_move({
        let press = press.clone();
        move |event| {
            let Some((x, y)) = press.get() else { return };
            let (dx, dy) = (event.pointer.viewport_x - x, event.pointer.viewport_y - y);
            if dx.hypot(dy) >= SLOP {
                press.set(None);
                event.viewport.window_command(WindowCommand::StartMove);
            }
        }
    });
    let up = on_pointer_up({
        let press = press.clone();
        move |_| press.set(None)
    });
    let cancel = move |_: &mut PointerCancelEvent| press.set(None);
    rsx! {
        <Element
            style={style.clone()}
            on_pointer_down={down}
            on_pointer_move={moved}
            on_pointer_up={up}
            on_pointer_cancel={cancel}
        >
            {children}
        </Element>
    }
}
