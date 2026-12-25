mod bubbling;
mod dragging;
mod watching;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use bubbling::Bubbling;
use dragging::Dragging;
use watching::Watching;

pub const OUTLINE: [&str; 6] = [
    "Try it",
    "From the inside out",
    "Following a drag",
    "On a touch screen",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn PointerPage() -> RsxNode {
    rsx! {
        <Paragraph>
            "Use these events to answer the mouse, a pen or a finger. Any element can have them. Most of the time "
            <Code text="on_click" />
            " is all you need. The others are for what is more than a button."
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "Move over the area, press and click in it, also twice and with the right button. Each line shows what the last event of its kind said. Positions count from the top left corner of the element."
            </Paragraph>
            <Watching />
        </Section>
        <Section title="From the inside out">
            <Paragraph>
                "An event starts at the innermost element under the pointer. Then its parent gets it, and so on up to the root. A handler that calls "
                <Code text="stop_propagation" />
                " ends that. Click each of the three boxes."
            </Paragraph>
            <Bubbling />
        </Section>
        <Section title="Following a drag">
            <Paragraph>
                "Moves go to whatever is under the pointer. A fast one leaves the disc behind, and the disc hears no more of it. "
                <Code text="request_pointer_capture" />
                " in the handler of the press sends everything to the disc until the button is released."
            </Paragraph>
            <Dragging />
        </Section>
        <Section title="On a touch screen">
            <Paragraph>
                "A finger causes the same events as a mouse, so buttons work without any changes. "
                <Code text="on_gesture" />
                " also tells you about double taps and long presses, about panning, and about pinching and turning with two fingers."
            </Paragraph>
        </Section>
        <Section title="Things to watch for">
            <Note title="Entering and leaving do not travel">
                <Paragraph>
                    <Code text="on_pointer_enter" />
                    " and "
                    <Code text="on_pointer_leave" />
                    " are only told to the element itself, not to its parents."
                </Paragraph>
            </Note>
            <Note title="Corners belong to the element">
                <Paragraph>
                    "The pointer counts as over an element within its whole rectangle, even where a round corner leaves nothing to see."
                </Paragraph>
            </Note>
            <Note title="A clickable element is not yet a button">
                <Paragraph>
                    "It cannot be reached with the keyboard. The button from the component library can, or you make the element focusable yourself."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Keyboard} />
                " is about everything without a pointer. "
                <PageLink page={Page::Transform} />
                " shows that events follow an element that is turned. "
                <PageLink page={Page::DragDrop} />
                " is for putting one thing on another."
            </Paragraph>
        </Section>
    }
}
