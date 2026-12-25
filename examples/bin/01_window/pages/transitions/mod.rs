mod curves;
mod moving;
mod sizing;
mod tilt_card;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use curves::Curves;
use moving::Moving;
use sizing::Resizing;
use tilt_card::TiltCard;

pub const OUTLINE: [&str; 6] = [
    "Try it",
    "Changes of size",
    "Changes of place",
    "Several at once",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn TransitionsPage() -> RsxNode {
    rsx! {
        <Paragraph>
            Use a transition when something changes and the eye should be able to follow. You change the style as always, on hover or with new state. The transition takes care of the way from the old value to the new one.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "A "
                <Code text="Transition" />
                " names a property and a duration in milliseconds. Its timing says when it is fast and when it is slow, and "
                <Code text="delay" />
                " lets it wait first. All four discs take the same time. Press the button again before they arrive: they turn around where they are."
            </Paragraph>
            <Curves />
        </Section>
        <Section title="Changes of size">
            <Paragraph>
                <Code text="Width" />
                " and "
                <Code text="Height" />
                " follow the size an element ends up with, whatever changed it. Here it is the text inside. No height was ever set."
            </Paragraph>
            <Resizing />
        </Section>
        <Section title="Changes of place">
            <Paragraph>
                <Code text="Position" />
                " does the same for the place an element has in its parent. Give the children of a list keys, and they glide to their new places when the order changes."
            </Paragraph>
            <Moving />
        </Section>
        <Section title="Several at once">
            <Paragraph>
                "An element can have a transition for each property, all with their own durations. Point at this card. It lifts and turns slowly, while its colors change at once."
            </Paragraph>
            <TiltCard />
        </Section>
        <Section title="Things to watch for">
            <Note title="The first look is not a change">
                <Paragraph>
                    "An element that is new in the window is there at once, in its final style. Use a keyframe animation to let it appear."
                </Paragraph>
            </Note>
            <Note title="Some values switch">
                <Paragraph>
                    "The size of the font, the line height and gradients have no transition. They change from one frame to the next."
                </Paragraph>
            </Note>
            <Note title="Sizes cost more than transforms">
                <Paragraph>
                    "While a size, a padding or a gap is on its way, the layout is computed again for each frame. Moving or scaling with a transform leaves it alone, and so does fading. Prefer those for large parts of a window."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Animation} />
                " is for motion that nobody has to start. "
                <PageLink page={Page::Styling} />
                " introduces hover, and "
                <PageLink page={Page::Keys} />
                " the keys of a list."
            </Paragraph>
        </Section>
    }
}
