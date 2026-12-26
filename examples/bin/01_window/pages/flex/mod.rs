mod growing;
mod placing;
mod playground;
mod shrinking;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use growing::Growing;
use placing::Placing;
use playground::Playground;
use shrinking::Shrinking;

pub const OUTLINE: [&str; 6] = [
    "Try it",
    "Sharing leftover room",
    "Giving way",
    "Placing children",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn FlexPage() -> RsxNode {
    rsx! {
        <Paragraph>
            Use flex when children have to agree on how to split a line: a toolbar, a form row, a sidebar next to its content. The children stay on one row or column, and grow or shrink until they fill it.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "Pick a box, then change what it does with the room. The properties of the container move all three. Once a box grows, it takes the leftover room, and "
                <Code text="justify_content" />
                " has none to place."
            </Paragraph>
            <Playground />
        </Section>
        <Section title="Sharing leftover room">
            <Paragraph>
                "Every child starts at its own size, or at its "
                <Code text="basis" />
                " if it has one. What is left of the line goes to the children with a "
                <Code text="grow" />
                " factor, in proportion to that factor. A child with "
                <Code text="grow" />
                " 0, the default, keeps its size."
            </Paragraph>
            <Growing />
            <Paragraph>
                "Growing divides the leftover room, not the whole line, so children with the same factor can still end up with different sizes. Give them a "
                <Code text="basis" />
                " of 0 and all of the line is leftover: now the factors alone decide."
            </Paragraph>
        </Section>
        <Section title="Giving way">
            <Paragraph>
                "When the children are too large for the line, they give up room by their "
                <Code text="shrink" />
                " factor, larger children more than small ones. Every child has "
                <Code text="shrink" />
                " 1 unless you say otherwise."
            </Paragraph>
            <Shrinking />
        </Section>
        <Section title="Placing children">
            <Paragraph>
                "If no child grows, "
                <Code text="justify_content" />
                " decides where the leftover room goes along the line, and "
                <Code text="align" />
                " places the children across it."
            </Paragraph>
            <Placing />
        </Section>
        <Section title="Things to watch for">
            <Note title="A width is not a promise">
                <Paragraph>
                    "A child with a width of 40 px still shrinks when the line is too short. Give icons, avatars and buttons "
                    <Code text="shrink" />
                    " 0 to keep them whole."
                </Paragraph>
            </Note>
            <Note title="Flex never wraps">
                <Paragraph>
                    "All children stay on one line. For cards or tags that continue on the next line, use "
                    <PageLink page={Page::Flow} />
                    " with "
                    <Code text="wrap" />
                    "."
                </Paragraph>
            </Note>
            <Note title="Flow does not resize its children">
                <Paragraph>
                    "A flow row leaves every child at its own size, even when they run out of the container. If something has to give way, the container has to be flex."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Layout} />
                " compares flex with the other modes. "
                <PageLink page={Page::Text} />
                " shows how text wraps in the room it gets."
            </Paragraph>
        </Section>
    }
}
