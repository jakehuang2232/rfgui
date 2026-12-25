mod counters;
mod props;
mod updating;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use counters::Counters;
use props::Props;
use updating::Updating;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "What a component is given",
    "Changing state",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn StatePage() -> RsxNode {
    rsx! {
        <Paragraph>
            Use components to split a window into parts that can be written, reused and changed on their own. A component is a function that returns what to show. What it has to remember between two calls is its state.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "These are three uses of one component. Each has a count of its own. Take C away and bring it back: it starts from 0, because state lasts as long as its component is in the window."
            </Paragraph>
            <Counters />
        </Section>
        <Section title="What a component is given">
            <Paragraph>
                "The parameters of the function are its props, the values that the place using it passes in. A prop of an "
                <Code text="Option" />
                " type may be left out. A parameter named "
                <Code text="children" />
                " takes what is nested inside the component."
            </Paragraph>
            <Props />
        </Section>
        <Section title="Changing state">
            <Paragraph>
                "A component reads its state when it renders, and an event handler asks for a new value with "
                <Code text="set" />
                " or "
                <Code text="update" />
                ". The change shows from the next render. A handler that is still running keeps seeing the value it was made with."
            </Paragraph>
            <Updating />
            <Paragraph>
                "Both buttons ask three times for one more. "
                <Code text="set" />
                " asks for the same number each time, as the count it read has not changed yet. "
                <Code text="update" />
                " is handed the newest value, so its three steps add up."
            </Paragraph>
        </Section>
        <Section title="Things to watch for">
            <Note title="Call hooks in the same order every time">
                <Paragraph>
                    "A component's state is found by the order of the calls. Call "
                    <Code text="use_state" />
                    " and the other hooks at the top of the component, never inside an if or a loop."
                </Paragraph>
            </Note>
            <Note title="Do not copy a prop into state">
                <Paragraph>
                    "The first value of a state is only used once. State that starts from a prop does not follow when the prop changes. Read the prop itself, or let both sides share one value."
                </Paragraph>
            </Note>
            <Note title="No code runs because a value changed">
                <Paragraph>
                    "There is no hook that watches a value. When a change has to save a file or start a request, do that in the event handler that makes the change."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Keys} />
                " shows how state stays with the right item of a list. "
                <PageLink page={Page::Sharing} />
                " shows how several components use one value."
            </Paragraph>
        </Section>
    }
}
