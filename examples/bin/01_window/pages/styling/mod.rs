mod card;
mod hovering;
mod inheriting;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use card::Card;
use hovering::Hovering;
use inheriting::Inheriting;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "What children take over",
    "While the pointer is over it",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn StylingPage() -> RsxNode {
    rsx! {
        <Paragraph>
            Use a style for everything about an element that is not its content: its size, its colors, its place. There are no style sheets and no class names. Every element says what it looks like, right where it is used.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "A style is a set of properties, and each of them can be any Rust value. Here they come from the settings. What a style leaves out keeps its default: no background, no border, no padding."
            </Paragraph>
            <Card />
        </Section>
        <Section title="What children take over">
            <Paragraph>
                "Most properties count for one element only. Those about text are handed down: "
                <Code text="color" />
                ", "
                <Code text="font" />
                ", "
                <Code text="font_size" />
                ", "
                <Code text="font_weight" />
                ", "
                <Code text="font_variant" />
                ", "
                <Code text="line_height" />
                ", "
                <Code text="text_wrap" />
                " and "
                <Code text="cursor" />
                ". Set them once on a container, and all the text inside follows, unless it says otherwise."
            </Paragraph>
            <Inheriting />
        </Section>
        <Section title="While the pointer is over it">
            <Paragraph>
                <Code text="hover" />
                " holds the properties that differ while the pointer is over the element. The rest stays as it is, and no state or event handler is needed."
            </Paragraph>
            <Hovering />
            <Paragraph>
                "An element counts as hovered while the pointer is over one of its children, too. That is why the card keeps its border when you point at the button in it."
            </Paragraph>
        </Section>
        <Section title="Things to watch for">
            <Note title="Only hover comes built in">
                <Paragraph>
                    "There is nothing like it for a pressed, a focused or a selected element. Keep that in state, and pick the style while rendering."
                </Paragraph>
            </Note>
            <Note title="Text areas do not hover">
                <Paragraph>
                    "A "
                    <Code text="TextArea" />
                    " ignores hover. Put it on the element around the field, which also has the border and the background."
                </Paragraph>
            </Note>
            <Note title="Colors do not change with the theme by themselves">
                <Paragraph>
                    "The engine knows no themes. The component library has one, and "
                    <Code text="use_theme" />
                    " returns its colors, sizes and spacing. This page uses nothing else, so it follows when you switch to dark."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Appearance} />
                " goes through what an element can look like. "
                <PageLink page={Page::Transitions} />
                " lets a hover fade in instead of switching."
            </Paragraph>
        </Section>
    }
}
