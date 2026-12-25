mod shared_history;
mod single_field;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use shared_history::SharedHistory;
use single_field::SingleField;

pub const OUTLINE: [&str; 5] = [
    "One history for a card",
    "A field on its own",
    "What makes a step",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn UndoPage() -> RsxNode {
    rsx! {
        <Paragraph>
            "Use an "
            <Code text="UndoManager" />
            " to let people take back what they did, whether they typed it or pressed a button for it. It keeps the steps in order and answers to Cmd+Z or Ctrl+Z."
        </Paragraph>
        <Section title="One history for a card">
            <Paragraph>
                "Everything inside an "
                <Code text="UndoManager" />
                " shares one history. Type in both fields, pick a color, then undo. Clear changes both fields and is still one step."
            </Paragraph>
            <SharedHistory />
            <Paragraph>
                "Fields record what is typed by themselves. For a change of your own, make it, then call "
                <Code text="register" />
                " with a name and two functions: one that takes the change back, and one that makes it again. The buttons ask the manager for that name, and whether there is anything to undo."
            </Paragraph>
        </Section>
        <Section title="A field on its own">
            <Paragraph>
                "Outside of a manager, each field keeps a history of its own. Code elsewhere reaches it through the "
                <Code text="NodeRef" />
                " of the field. "
                <Code text="on_change" />
                " says whether the text was edited, undone or redone."
            </Paragraph>
            <SingleField />
        </Section>
        <Section title="What makes a step">
            <Paragraph>
                "A run of typing is one step. It ends when you pause for a second or move the caret. Everything that one event records is one step, too. A manager keeps the last 100 steps, or as many as you tell it to."
            </Paragraph>
        </Section>
        <Section title="Things to watch for">
            <Note title="The nearest manager answers the keys">
                <Paragraph>
                    "Cmd+Z goes to the manager around the element with the focus. With the focus somewhere else, nothing is undone."
                </Paragraph>
            </Note>
            <Note title="Clear the history with the document">
                <Paragraph>
                    "After another document was loaded, the old steps no longer fit. Call "
                    <Code text="clear" />
                    "."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::TextEditing} />
                " shows what else a field can do. "
                <PageLink page={Page::Sharing} />
                " explains how the buttons find the manager around them."
            </Paragraph>
        </Section>
    }
}
