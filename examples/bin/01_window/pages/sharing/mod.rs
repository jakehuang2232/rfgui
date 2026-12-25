mod binding;
mod context;
mod global;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use binding::SharedBinding;
use context::Units;
use global::Starring;

pub const OUTLINE: [&str; 5] = [
    "Handing it down",
    "Providing it to a subtree",
    "One for the whole window",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn SharingPage() -> RsxNode {
    rsx! {
        <Paragraph>
            When two components need the same value, keep it once and let both use it. Where to keep it depends on how far apart they are.
        </Paragraph>
        <Section title="Handing it down">
            <Paragraph>
                "Keep the state in the closest component that contains everyone who needs it, and pass a "
                <Code text="Binding" />
                " to them as a prop. A binding reads the value and can also set it, so the slider and the field below never disagree."
            </Paragraph>
            <SharedBinding />
        </Section>
        <Section title="Providing it to a subtree">
            <Paragraph>
                "A value that many components read, at any depth, would have to pass through all the components in between. A "
                <Code text="Provider" />
                " offers it to everything inside, and "
                <Code text="use_context" />
                " picks it up. The closest provider counts, so a part of the tree can have a value of its own."
            </Paragraph>
            <Units />
        </Section>
        <Section title="One for the whole window">
            <Paragraph>
                <Code text="use_global_state" />
                " reaches one value from anywhere in the window. The theme of this window is kept that way. A global state belongs to no component, so it outlives them: star this page, open another one and come back."
            </Paragraph>
            <Starring />
        </Section>
        <Section title="Things to watch for">
            <Note title="Start with a binding">
                <Paragraph>
                    "Props show where a value comes from. Use a provider when props would only be passed along, and a global state for what belongs to the window, such as its theme or the open document."
                </Paragraph>
            </Note>
            <Note title="Values are told apart by their type">
                <Paragraph>
                    "A provider and a global state are both found by the type of the value. Give each its own struct. Two values of type "
                    <Code text="String" />
                    " would be taken for one."
                </Paragraph>
            </Note>
            <Note title="Create a global state before using it">
                <Paragraph>
                    <Code text="use_global_state" />
                    " panics when nobody has set a first value yet. Do that once, near the root of the app."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Memo} />
                " shows who renders again when a shared value changes. "
                <PageLink page={Page::Undo} />
                " has text areas that share one history through a provider."
            </Paragraph>
        </Section>
    }
}
