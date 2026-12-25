mod modes;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use modes::Modes;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "Which one to use",
    "Outside of the layout",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn LayoutPage() -> RsxNode {
    rsx! {
        <Paragraph>
            Every element decides how its own children are arranged. There are three modes, and they differ in one thing: what happens when the children do not fit.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "The children are the same each time: a square, a text and a button. Make the container narrower and compare."
            </Paragraph>
            <Modes />
        </Section>
        <Section title="Which one to use">
            <Paragraph>
                <PageLink page={Page::Flow} />
                " puts children one after the other and leaves each at its own size. Use it for the sections of a page, for lists, and, with wrapping, for tags and cards."
            </Paragraph>
            <Paragraph>
                <PageLink page={Page::Flex} />
                " keeps children on one line and sizes them to fit. Use it when a child has to make room for the others or fill what is left, as in a toolbar."
            </Paragraph>
            <Paragraph>
                <PageLink page={Page::Inline} />
                " runs children together with the text around them. Use it for sentences with links, badges or icons."
            </Paragraph>
            <Paragraph>
                "For cells that line up in both directions, the component library has a "
                <PageLink page={Page::Grid} />
                ". It is built on "
                <Code text="LayoutPolicy" />
                ", which lets you write a layout of your own."
            </Paragraph>
        </Section>
        <Section title="Outside of the layout">
            <Paragraph>
                "An element with an absolute position takes no part in this. Its siblings are arranged as if it were not there. See "
                <PageLink page={Page::Positioning} />
                "."
            </Paragraph>
        </Section>
        <Section title="Things to watch for">
            <Note title="Inline is the default">
                <Paragraph>
                    "An element that sets no layout arranges its children like words in a line. If things unexpectedly stand side by side, set a flow column."
                </Paragraph>
            </Note>
            <Note title="The mode belongs to the parent">
                <Paragraph>
                    "Setting a layout on an element changes its children, not its own place. That is up to the element around it."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Sizing} />
                " explains the widths and heights that every mode starts from. "
                <PageLink page={Page::Scrolling} />
                " shows what to do with content that is larger than its container."
            </Paragraph>
        </Section>
    }
}
