mod nested;
mod playground;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use nested::Nested;
use playground::Playground;

pub const OUTLINE: [&str; 4] = [
    "Try it",
    "Elements that wrap",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn InlinePage() -> RsxNode {
    rsx! {
        <Paragraph>
            Use inline layout for text with something in it: a link, a badge, an icon. Everything flows in lines, like the words of a sentence. The paragraphs of these pages are made this way.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "A line is as tall as the tallest thing on it. "
                <Code text="vertical_align" />
                " decides where the others sit in that height. "
                <Code text="Baseline" />
                ", the default, puts letters of any size on one line of writing."
            </Paragraph>
            <Playground />
        </Section>
        <Section title="Elements that wrap">
            <Paragraph>
                "An element without a width of its own is part of the line too. When its text reaches the end, the element continues on the next line. Its padding and rounded corners stay at its two ends."
            </Paragraph>
            <Nested />
        </Section>
        <Section title="Things to watch for">
            <Note title="A width makes a box">
                <Paragraph>
                    "An element with a width or a layout of its own stays in one piece. It moves to the next line as a whole when it does not fit."
                </Paragraph>
            </Note>
            <Note title="Vertical padding does not move the lines apart">
                <Paragraph>
                    "The background of an element with a lot of padding can reach into the lines above and below. Raise the "
                    <Code text="line_height" />
                    " to make room for it."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Text} />
                " shows where lines break in different scripts. "
                <PageLink page={Page::Layout} />
                " compares inline with the other modes."
            </Paragraph>
        </Section>
    }
}
