mod list;
mod moving;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use list::TaskList;
use moving::Moving;

pub const OUTLINE: [&str; 4] = [
    "Try it",
    "Moving to another parent",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn KeysPage() -> RsxNode {
    rsx! {
        <Paragraph>
            Give the items of a list a key when they can be added, removed or sorted. The key tells the engine which item is which, so each one keeps its own state wherever it ends up.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "The check marks are state of the rows, not part of the list. Tick a task, then change the order. Do the same without keys: the mark stays in its place while the names move on."
            </Paragraph>
            <TaskList />
            <Paragraph>
                "Without a key, a component is known by its position among its siblings and by its type. That is enough for a layout that does not change, and for lists that only grow at the end."
            </Paragraph>
        </Section>
        <Section title="Moving to another parent">
            <Paragraph>
                "A key counts within one parent. A component that moves to another one starts over there, unless it has a "
                <Code text="GlobalKey" />
                ". That one is known in the whole window. Click, scroll and start the bar, then move the card."
            </Paragraph>
            <Moving />
        </Section>
        <Section title="Things to watch for">
            <Note title="The index is not a key">
                <Paragraph>
                    "The third item has index 2 before and after sorting, whichever item it is. Use something that belongs to the item, such as the id of its record."
                </Paragraph>
            </Note>
            <Note title="A new key is a new component">
                <Paragraph>
                    "Changing the key of a component throws its state away. That can be useful: this window keys each page, so a page always opens scrolled to its top."
                </Paragraph>
            </Note>
            <Note title="Use a GlobalKey once">
                <Paragraph>
                    "Two components with the same "
                    <Code text="GlobalKey" />
                    " in one window are an error, and the render panics."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::State} />
                " explains the state that a key keeps in place. "
                <PageLink page={Page::Scrolling} />
                " has a list that only builds the rows in view."
            </Paragraph>
        </Section>
    }
}
