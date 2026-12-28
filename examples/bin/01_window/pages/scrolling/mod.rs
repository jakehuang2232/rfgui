mod containers;
mod long_list;
mod moving;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use containers::Containers;
use long_list::LongList;
use moving::ScrollingFromCode;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "Scrolling from code",
    "Very long lists",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn ScrollingPage() -> RsxNode {
    rsx! {
        <Paragraph>
            Set a scroll direction on an element whose content may be larger than the element itself. The engine takes care of the wheel, of touch and of the scrollbar.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "The scrollbars come out while you scroll, or when the mouse goes to their edge. Drag one, or click beside it. With a mouse you can also click the middle button and move away from there."
            </Paragraph>
            <Containers />
        </Section>
        <Section title="Scrolling from code">
            <Paragraph>
                "A "
                <Code text="NodeRef" />
                " points at an element, and can tell it to scroll. "
                <Code text="scroll_to" />
                " moves its content to a position. "
                <Code text="scroll_into_view" />
                " is sent to the thing you want to see, and moves the containers around it as far as needed. "
                <Code text="on_scroll" />
                " reports the new position, whoever caused it."
            </Paragraph>
            <ScrollingFromCode />
        </Section>
        <Section title="Very long lists">
            <Paragraph>
                "A thousand rows can simply be children. With many more, building them all takes time and memory for rows that nobody sees. "
                <Code text="VirtualList" />
                " only builds the ones in view, and a few beside them."
            </Paragraph>
            <LongList />
        </Section>
        <Section title="Things to watch for">
            <Note title="A container needs a size">
                <Paragraph>
                    "An element without a height grows with its content, so there is never anything to scroll. Give it a height, or put it into a flex column with a height: there it takes the room its siblings leave."
                </Paragraph>
            </Note>
            <Note title="At the end, the outside scrolls">
                <Paragraph>
                    "A list that has reached its end stops there, so that a swipe does not carry on into the container around it. Scroll again after a short pause, or with the pointer elsewhere, and that one moves. Here that is the page."
                </Paragraph>
            </Note>
            <Note title="Rows out of view are gone">
                <Paragraph>
                    "A row of a "
                    <Code text="VirtualList" />
                    " loses its state when it leaves the view. Keep what has to last outside of the row."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Sizing} />
                " explains heights in percent. "
                <PageLink page={Page::Positioning} />
                " shows what happens to a label when its anchor scrolls away."
            </Paragraph>
        </Section>
    }
}
