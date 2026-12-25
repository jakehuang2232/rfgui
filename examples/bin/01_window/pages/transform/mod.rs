mod depth;
mod flip_card;
mod hit_testing;
mod playground;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use depth::Depth;
use flip_card::FlipCard;
use hit_testing::HitTesting;
use playground::Playground;

pub const OUTLINE: [&str; 6] = [
    "Try it",
    "Into the third dimension",
    "The back of a card",
    "The pointer goes along",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn TransformPage() -> RsxNode {
    rsx! {
        <Paragraph>
            Use a transform to move, turn or scale an element without disturbing what is around it. The layout does not know about it, which makes it the cheapest way to set something in motion.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "A transform is a list of steps, and their order matters: after a turn, moving to the right follows the turned element. "
                <Code text="transform_origin" />
                " is the point that stays put while the element turns or grows. The outline shows where the layout has put the box."
            </Paragraph>
            <Playground />
        </Section>
        <Section title="Into the third dimension">
            <Paragraph>
                <Code text="Rotate::x" />
                " and "
                <Code text="Rotate::y" />
                " tip an element away from you. "
                <Code text="Perspective" />
                " makes the far side smaller. The number is your distance from the window: the closer you are, the stronger the effect. Put it first in the list."
            </Paragraph>
            <Depth />
        </Section>
        <Section title="The back of a card">
            <Paragraph>
                "Seen from behind, an element shows its content mirrored. With "
                <Code text="BackfaceVisibility::Hidden" />
                " it is not drawn at all. Two elements back to back, half a turn apart, make a card with two sides. Click it."
            </Paragraph>
            <FlipCard />
        </Section>
        <Section title="The pointer goes along">
            <Paragraph>
                "Events go by what you see, also in three dimensions. The dot marks where the element says the pointer is, in its own coordinates."
            </Paragraph>
            <HitTesting />
        </Section>
        <Section title="Things to watch for">
            <Note title="Nobody makes room">
                <Paragraph>
                    "An element that is moved or enlarged covers its neighbors, and it is cut off at the edge of its parent. Leave space around it."
                </Paragraph>
            </Note>
            <Note title="Each element has a space of its own">
                <Paragraph>
                    "Children of a turned element lie flat on it. They cannot stand out from it, or turn their backs while it faces you."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Transitions} />
                " and "
                <PageLink page={Page::Animation} />
                " set a transform in motion. "
                <PageLink page={Page::Positioning} />
                " moves an element for good."
            </Paragraph>
        </Section>
    }
}
