mod board;
mod exchange;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{
    DragEffect, DragPayload, PointerDownEvent, PointerDownHandlerProp, PointerMoveEvent,
    PointerMoveHandlerProp, RsxNode, component, on_pointer_down, on_pointer_move, rsx, use_state,
};
use board::Board;
use exchange::Exchange;
use std::cell::Cell;
use std::rc::Rc;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "How a drag starts",
    "Between apps",
    "Things to watch for",
    "Related pages",
];

/// How far a press moves, in pixels, before it counts as a drag.
const THRESHOLD: f32 = 4.0;

/// The handlers that let the user drag an element. A press that hardly moves
/// is still a click.
fn use_drag_source(
    payload: Vec<DragPayload>,
    effect: DragEffect,
) -> (PointerDownHandlerProp, PointerMoveHandlerProp) {
    let press = use_state(|| Rc::new(Cell::new(None::<(f32, f32)>))).get();
    let pressed = press.clone();
    let down = on_pointer_down(move |event: &mut PointerDownEvent| {
        pressed.set(Some((event.pointer.viewport_x, event.pointer.viewport_y)));
    });
    let drag = on_pointer_move(move |event: &mut PointerMoveEvent| {
        let pointer = &event.pointer;
        let Some((x, y)) = press.get().filter(|_| pointer.buttons.left) else {
            return;
        };
        if (pointer.viewport_x - x).hypot(pointer.viewport_y - y) > THRESHOLD {
            press.set(None);
            let source = event.meta.current_target_id();
            let mut viewport = event.meta.viewport();
            viewport.start_drag(source, payload.clone(), effect);
        }
    });
    (down, drag)
}

#[component]
pub fn DragDropPage() -> RsxNode {
    rsx! {
        <Paragraph>
            Use drag and drop to let the user put one thing on another: a card into a column, a picture into a mail, a file into your window. Elements of one window and other apps go through the same events.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "Drag a card into another column. A column that would take it says so with its border. Let go anywhere else, and the card stays where it was."
            </Paragraph>
            <Board />
            <Paragraph>
                "While something is dragged, "
                <Code text="on_drag_over" />
                " asks the elements under the pointer, from the inside out. One that wants it calls "
                <Code text="accept" />
                ", and only then gets "
                <Code text="on_drop" />
                " when the button is released. At the end, "
                <Code text="on_drag_end" />
                " tells the element that was dragged how it went."
            </Paragraph>
        </Section>
        <Section title="How a drag starts">
            <Paragraph>
                "You decide when a press turns into a drag. The cards wait until the pointer has moved by a few pixels, so that they can still be clicked. Then they call "
                <Code text="start_drag" />
                ", with what they carry and with what may be done with it: "
                <Code text="Copy" />
                ", "
                <Code text="Move" />
                " or "
                <Code text="Link" />
                ". A drag may also carry nothing, as with these cards. The board remembers itself which one it is."
            </Paragraph>
        </Section>
        <Section title="Between apps">
            <Paragraph>
                "Drag the text or the picture into the area, or out of the window into another app. Then bring something back from there, such as a few files."
            </Paragraph>
            <Exchange />
            <Paragraph>
                "One drag can carry several forms of the same thing, and the receiver takes the one it can use. The text here has some HTML with it, so a mail gets the word in bold and a plain editor gets just the words."
            </Paragraph>
        </Section>
        <Section title="Things to watch for">
            <Note title="Not every system goes beyond the window">
                <Paragraph>
                    "Dragging into other apps works on macOS and Windows. On Linux and in a browser, a drag stays in the window. What can be brought in differs as well: on Linux it is files at most."
                </Paragraph>
            </Note>
            <Note title="Read the content when it is dropped">
                <Paragraph>
                    "What comes from another app is gone once "
                    <Code text="on_drop" />
                    " has returned. Take what you need there, not later."
                </Paragraph>
            </Note>
            <Note title="A drop is not leaving">
                <Paragraph>
                    "An element hears of "
                    <Code text="on_drag_leave" />
                    " when the drag is over neither it nor its children any more. After a drop it does not. Clear what you highlight in "
                    <Code text="on_drop" />
                    " or "
                    <Code text="on_drag_end" />
                    " as well."
                </Paragraph>
            </Note>
            <Note title="Nothing follows the pointer by itself">
                <Paragraph>
                    "The engine does not draw what is being dragged. The board does that on its own: it places a copy of the card where "
                    <Code text="on_drag_over" />
                    " says the pointer is."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Pointer} />
                " shows how to move an element around freely, without a place to drop it. "
                <PageLink page={Page::Keys} />
                " explains what a card keeps when it changes its column."
            </Paragraph>
        </Section>
    }
}
