mod header;
mod hidden;
mod lens;
mod playground;
mod sheet;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use header::Header;
use hidden::Hidden;
use lens::Lens;
use playground::Playground;
use sheet::Sheet;

pub const OUTLINE: [&str; 7] = [
    "Try it",
    "Glass that bends light",
    "Over content that scrolls",
    "Until the pointer is there",
    "Moving and fading",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn BackdropPage(animation_on: bool) -> RsxNode {
    rsx! {
        <Paragraph>
            Use a backdrop to put something on top of a busy picture without hiding all of it: a bar, a menu, a card. What is behind stays visible as color and light, and the text in front stays easy to read.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                <Code text="backdrop" />
                " takes one effect, or a list that applies in order. The element needs a background that lets some of the picture through, or none at all."
            </Paragraph>
            <Playground animation_on={animation_on} />
        </Section>
        <Section title="Glass that bends light">
            <Paragraph>
                <Code text="Backdrop::glass" />
                " makes the element a thick piece of glass with round edges. Drag it over the letter, and change what it is like. With a blur in the same list, it is frosted."
            </Paragraph>
            <Lens />
        </Section>
        <Section title="Over content that scrolls">
            <Paragraph>
                "The bar lies on top of the list. Scroll the list to see the colors pass below it."
            </Paragraph>
            <Header />
        </Section>
        <Section title="Until the pointer is there">
            <Paragraph>
                "A "
                <Code text="hover" />
                " style can have a backdrop of its own, and a transition goes from one to the other. Here a blur covers the answers, and it goes away below the pointer."
            </Paragraph>
            <Hidden />
        </Section>
        <Section title="Moving and fading">
            <Paragraph>
                "A backdrop follows the "
                <Code text="transform" />
                " and the "
                <Code text="opacity" />
                " of its element. This note grows and fades in as one piece, and at each moment it blurs what is behind it right then."
            </Paragraph>
            <Sheet />
        </Section>
        <Section title="Things to watch for">
            <Note title="An ancestor that moves or fades shuts it in">
                <Paragraph>
                    "Inside of an element with a "
                    <Code text="transform" />
                    " or an "
                    <Code text="opacity" />
                    " below 1, a backdrop only sees what is in there too. Set these on the element that has the backdrop instead."
                </Paragraph>
            </Note>
            <Note title="It costs something while the picture behind it changes">
                <Paragraph>
                    "Every frame then blurs again. While nothing changes there, the blurred picture is kept, whatever happens on top of it."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Appearance} />
                " has the shadows and corners that go well with it. "
                <PageLink page={Page::Transitions} />
                " explains how one style changes into another."
            </Paragraph>
        </Section>
    }
}
