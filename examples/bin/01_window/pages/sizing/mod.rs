mod limits;
mod units;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use limits::Limits;
use units::Units;

pub const OUTLINE: [&str; 4] = [
    "Try it",
    "Smallest and largest size",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn SizingPage() -> RsxNode {
    rsx! {
        <Paragraph>
            Leave a size out and an element is as large as its content. Set one when it should be a certain size, or follow the element or the window around it.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "Pick a width for the box, then change the container. Only the widths in percent follow it. "
                <Code text="vw" />
                " follows the window instead."
            </Paragraph>
            <Units />
            <Paragraph>
                <Code text="calc" />
                " combines two lengths, such as all of the width except 60 px. The engine works it out during layout, so it stays right when the container changes."
            </Paragraph>
        </Section>
        <Section title="Smallest and largest size">
            <Paragraph>
                <Code text="min_width" />
                " and "
                <Code text="max_width" />
                " limit whatever the width turns out to be. The text column of this page has a width of 100% and a largest width, so its lines do not get too long in a wide window."
            </Paragraph>
            <Limits />
        </Section>
        <Section title="Things to watch for">
            <Note title="Padding and border are inside">
                <Paragraph>
                    "A box with a width of 100 px and a padding of 10 px is 100 px wide and leaves 80 px for its content. Percentages are taken of that inner room of the container."
                </Paragraph>
            </Note>
            <Note title="A height in percent needs a height around it">
                <Paragraph>
                    "If the container is as tall as its content, there is nothing to take a percentage of, and the child is as tall as its own content, as if it had no height set. Give the container a height, or let a flex container around it give it one."
                </Paragraph>
            </Note>
            <Note title="The smallest size wins">
                <Paragraph>
                    "When the two limits contradict each other, "
                    <Code text="min_width" />
                    " counts."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Flex} />
                " lets children fill the room that is left. "
                <PageLink page={Page::Scrolling} />
                " is for content that is larger than its container."
            </Paragraph>
        </Section>
    }
}
