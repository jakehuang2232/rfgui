mod deleting;
mod mounting;
mod stopwatch;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use deleting::Deleting;
use mounting::Mounting;
use stopwatch::Stopwatch;

pub const OUTLINE: [&str; 5] = [
    "Again and again",
    "Once, a little later",
    "When a component comes and goes",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn LifecyclePage() -> RsxNode {
    rsx! {
        <Paragraph>
            Most code of a component runs while it renders or in answer to an event. These hooks are for the rest: code that waits for a moment, and code that has to run at the start and at the end.
        </Paragraph>
        <Section title="Again and again">
            <Paragraph>
                <Code text="use_interval" />
                " calls a function at a fixed pace while it is enabled. The timer belongs to the component. Leave this page, and it stops."
            </Paragraph>
            <Stopwatch />
        </Section>
        <Section title="Once, a little later">
            <Paragraph>
                <Code text="use_timeout" />
                " calls a function once, after a delay. The delay starts when the timeout gets enabled. Turning it off in time cancels it."
            </Paragraph>
            <Deleting />
        </Section>
        <Section title="When a component comes and goes">
            <Paragraph>
                <Code text="use_mount" />
                " runs a function after the first render of a component. That function may return another one, which runs when the component leaves the window. Use the pair for what has to be opened and closed, such as a connection."
            </Paragraph>
            <Mounting />
        </Section>
        <Section title="Things to watch for">
            <Note title="A timeout fires once">
                <Paragraph>
                    "One that has fired stays quiet, however often its component renders. To use it again, turn it off and on. For something that repeats, there is "
                    <Code text="use_interval" />
                    "."
                </Paragraph>
            </Note>
            <Note title="A new pace starts over">
                <Paragraph>
                    "Rendering does not disturb a running timer, but a different interval or delay does: the wait begins again from that moment."
                </Paragraph>
            </Note>
            <Note title="Do not animate with an interval">
                <Paragraph>
                    "A timer that moves something renders the component at every step. A transition or a keyframe animation runs without rendering, and in step with the display."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Transitions} />
                " and "
                <PageLink page={Page::Animation} />
                " show how to move things over time. "
                <PageLink page={Page::Keys} />
                " explains when a component counts as a new one."
            </Paragraph>
        </Section>
    }
}
