mod appearing;
mod keyframes;
mod loading;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use appearing::Appearing;
use keyframes::Keyframes;
use loading::Loading;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "One after another",
    "Letting something appear",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn AnimationPage(animation_on: bool) -> RsxNode {
    rsx! {
        <Paragraph>
            Use a keyframe animation for motion that starts by itself, takes several steps or goes on forever: a loading sign, a hint that something needs attention, an entrance. For a change from one style to another, a transition is simpler.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "A "
                <Code text="Keyframe" />
                " is a style at a point between 0, the start, and 1, the end. This animation has three of them. An "
                <Code text="Animator" />
                " plays it: how fast, how often and in which direction. It can also be paused."
            </Paragraph>
            <Keyframes animation_on={animation_on} />
        </Section>
        <Section title="One after another">
            <Paragraph>
                "These dots all play the same animation. Each one starts a little later than the one before, thanks to a "
                <Code text="delay" />
                "."
            </Paragraph>
            <Loading animation_on={animation_on} />
        </Section>
        <Section title="Letting something appear">
            <Paragraph>
                "An animation starts when its element enters the window. Played once, that makes an entrance. While a card waits for its turn, "
                <Code text="FillMode::Both" />
                " shows the first keyframe, so it stays invisible until then. Afterwards the last one stays."
            </Paragraph>
            <Appearing animation_on={animation_on} />
        </Section>
        <Section title="Things to watch for">
            <Note title="Give it a duration">
                <Paragraph>
                    "Without one, an animation lasts 0 milliseconds, and there is nothing to see."
                </Paragraph>
            </Note>
            <Note title="A new value starts it over">
                <Paragraph>
                    "Rendering again with the same animator changes nothing. When any part of it differs, it begins from the start. To play one again as it is, give the element another key."
                </Paragraph>
            </Note>
            <Note title="Some people prefer less motion">
                <Paragraph>
                    "The system has a setting for that, and "
                    <Code text="use_platform().reduce_motion" />
                    " tells you what they chose. Leave out what is only there to look nice."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Transitions} />
                " animates changes of a style. "
                <PageLink page={Page::Transform} />
                " goes through moving, turning and scaling."
            </Paragraph>
        </Section>
    }
}
