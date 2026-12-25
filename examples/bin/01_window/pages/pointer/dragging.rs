use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{Border, BorderRadius, Cursor, Length, Position};
use crate::rfgui::ui::{
    PointerDownEvent, PointerMoveEvent, PointerUpEvent, RsxNode, component, rsx, use_state,
};
use crate::rfgui::view::Element;
use crate::rfgui_components::use_theme;

const AREA: (f32, f32) = (480.0, 200.0);
const DISC: f32 = 44.0;

#[component]
pub fn Dragging() -> RsxNode {
    let (theme, _) = use_theme();
    let captures = use_state(|| 1_usize);
    let position = use_state(|| (60.0_f32, 78.0_f32));
    // From the corner of the disc to the pointer, while it is held.
    let held = use_state(|| None::<(f32, f32)>);
    let (x, y) = position.get();
    let does_capture = captures.get() == 1;
    let (grab, holding, release) = (held.clone(), held.binding(), held.clone());
    rsx! {
        <Example>
            <Settings>
                <Choice property="request_pointer_capture" options={vec!["off", "on"]} selected={captures.get()} on_pick={pick(&captures)} />
            </Settings>
            <Element style={{
                width: Length::px(AREA.0),
                max_width: Length::percent(100.0),
                height: Length::px(AREA.1),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                <Element
                    style={{
                        position: Position::absolute().left(Length::px(x)).top(Length::px(y)),
                        width: Length::px(DISC),
                        height: Length::px(DISC),
                        background: theme.color.primary.base.clone(),
                        border_radius: BorderRadius::uniform(Length::percent(50.0)),
                        cursor: if held.get().is_some() { Cursor::Grabbing } else { Cursor::Grab },
                    }}
                    on_pointer_down={move |event: &mut PointerDownEvent| {
                        let pointer = &event.pointer;
                        grab.set(Some((pointer.viewport_x - x, pointer.viewport_y - y)));
                        if does_capture {
                            event.meta.request_pointer_capture();
                        }
                    }}
                    on_pointer_move={move |event: &mut PointerMoveEvent| {
                        let pointer = &event.pointer;
                        let Some((dx, dy)) = holding.get_committed().filter(|_| pointer.buttons.left) else {
                            return;
                        };
                        position.set((
                            (pointer.viewport_x - dx).clamp(0.0, AREA.0 - DISC - 2.0),
                            (pointer.viewport_y - dy).clamp(0.0, AREA.1 - DISC - 2.0),
                        ));
                    }}
                    on_pointer_up={move |_: &mut PointerUpEvent| release.set(None)}
                />
            </Element>
        </Example>
    }
}
