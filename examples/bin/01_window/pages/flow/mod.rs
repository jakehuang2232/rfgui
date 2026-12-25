mod columns;
mod playground;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use columns::Columns;
use playground::Playground;

pub const OUTLINE: [&str; 4] = [
    "Try it",
    "Making a column line up",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn FlowPage() -> RsxNode {
    rsx! {
        <Paragraph>
            Use flow when every child should simply have the size it needs: sections below each other, a list, a row of tags. A flow never makes a child smaller or larger to fill a line.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "Without "
                <Code text="wrap" />
                ", all children stay on one line, even past the end of the container. With it, a child that does not fit starts the next line, and each line is justified and aligned on its own."
            </Paragraph>
            <Playground />
        </Section>
        <Section title="Making a column line up">
            <Paragraph>
                "In a column, a child is as wide as its content. To make them all equally wide, either give each a width of 100%, which fills the container, or set "
                <Code text="cross_size" />
                " to "
                <Code text="Stretch" />
                ", which makes them as wide as the widest one."
            </Paragraph>
            <Columns />
        </Section>
        <Section title="Things to watch for">
            <Note title="A long text pushes its neighbors out">
                <Paragraph>
                    "In a row, a text wraps at the width of the container, not at the room its neighbors leave. If it should make room for an icon or a button, use flex."
                </Paragraph>
            </Note>
            <Note title="Stretch looks at the siblings">
                <Paragraph>
                    <Code text="Stretch" />
                    " matches the largest child on the line, not the container, and leaves children alone that have a size of their own."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Flex} />
                " shares the room of a line among its children. "
                <PageLink page={Page::Sizing} />
                " explains widths in percent."
            </Paragraph>
        </Section>
    }
}
