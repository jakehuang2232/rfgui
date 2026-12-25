mod gallery;
mod labels;
mod spinner;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use gallery::Gallery;
use labels::Labels;
use spinner::Spinner;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "Beside a label",
    "Icons that move",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn IconsPage(animation_on: bool) -> RsxNode {
    rsx! {
        <Paragraph>
            "Use icons where a small picture says it faster than a word. The component library has all Material Symbols, each as a component of its own: "
            <Code text="HomeIcon" />
            ", "
            <Code text="SearchIcon" />
            " and so on. Your app only contains the ones it uses."
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "An icon is a character of a font. "
                <Code text="font_size" />
                " makes it larger, "
                <Code text="color" />
                " paints it, and it takes both over from its parent, as text does."
            </Paragraph>
            <Gallery />
        </Section>
        <Section title="Beside a label">
            <Paragraph>
                "In a row, center the icon and the label on each other. Buttons from the component library have a "
                <Code text="start_icon" />
                " that takes care of this."
            </Paragraph>
            <Labels />
        </Section>
        <Section title="Icons that move">
            <Paragraph>
                "An icon takes a style like an element, with transitions and animations. This one turns once a second."
            </Paragraph>
            <Spinner animation_on={animation_on} />
        </Section>
        <Section title="Things to watch for">
            <Note title="A screen reader skips icons">
                <Paragraph>
                    "They count as decoration. Give a button that only has an icon a name of its own, with the "
                    <Code text="accessible_name" />
                    " of an "
                    <Code text="IconButton" />
                    " or with "
                    <Code text="semantics" />
                    "."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Media} />
                " shows drawings of your own. "
                <PageLink page={Page::Animation} />
                " explains how the turning works."
            </Paragraph>
        </Section>
    }
}
