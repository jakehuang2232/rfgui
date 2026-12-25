mod steps;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use steps::Steps;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "The four steps",
    "What starts a frame",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn FramePage(animation_on: bool) -> RsxNode {
    rsx! {
        <Paragraph>
            The engine keeps everything that is in the window: the elements, their places and how they are drawn. A new frame only works out what is different from the last one. How much that is depends on what you change.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "Pick what changes on the card. The marked steps have work to do for it, and the others are passed over."
            </Paragraph>
            <Steps animation_on={animation_on} />
        </Section>
        <Section title="The four steps">
            <Paragraph>
                "First, the engine "
                <Code text="renders" />
                " the components whose state or props have changed, and those around them. It compares what they return with what they returned last time, and updates only the elements that differ."
            </Paragraph>
            <Paragraph>
                "The "
                <Code text="layout" />
                " gives elements their sizes and places. It starts where a size, a text or a child has changed, and goes as far as that has an effect on others."
            </Paragraph>
            <Paragraph>
                "Then the engine "
                <Code text="records" />
                " how the changed elements look, as a list of simple shapes: boxes, letters, shadows and pictures."
            </Paragraph>
            <Paragraph>
                "Last, the GPU "
                <Code text="draws" />
                " the window from that list. Moving, turning, fading and scrolling only take part here. The list stays the same, and it is shown in another way."
            </Paragraph>
        </Section>
        <Section title="What starts a frame">
            <Paragraph>
                "Nothing is drawn while nothing happens, and the window takes no computing time. A frame follows when state changes, while a transition or an animation runs, when something is scrolled or hovered, and when a picture has been loaded."
            </Paragraph>
            <Paragraph>
                "All the state that one event changes goes into the same frame. A handler may set five values, and the components render once."
            </Paragraph>
        </Section>
        <Section title="Things to watch for">
            <Note title="Slow code stops the window">
                <Paragraph>
                    "Handlers and components run on the same thread as the frames. If one of them reads a large file, nothing moves until it is done. Do such work on another thread, and send the result back with "
                    <Code text="ui_channel" />
                    "."
                </Paragraph>
            </Note>
            <Note title="Sizes come after rendering">
                <Paragraph>
                    "While a component renders, its elements have no size yet. Let the layout decide with percentages and flex. An event handler can look up how large an element has become."
                </Paragraph>
            </Note>
            <Note title="Rendering is not the place to act">
                <Paragraph>
                    "The engine decides when a component renders, and leaves it out when it can. Saving a file or sending a request belongs in an event or a timer."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Memo} />
                " goes into the first step, and "
                <PageLink page={Page::Surfaces} />
                " into the last one. "
                <PageLink page={Page::Performance} />
                " turns all of this into advice."
            </Paragraph>
        </Section>
    }
}
