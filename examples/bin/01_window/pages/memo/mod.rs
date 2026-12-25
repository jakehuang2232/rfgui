mod computing;
mod rendering;
mod rows;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use computing::Computing;
use rendering::Rendering;
use rows::Rows;
use std::cell::Cell;
use std::rc::Rc;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "Handlers that stay the same",
    "Results that stay the same",
    "Things to watch for",
    "Related pages",
];

/// How often the calling component has rendered, this time included.
fn use_render_count() -> u32 {
    let count = use_state(|| Rc::new(Cell::new(0_u32))).get();
    count.set(count.get() + 1);
    count.get()
}

#[component]
pub fn MemoPage() -> RsxNode {
    rsx! {
        <Paragraph>
            To render a component is to call its function. The engine leaves out the components that would return the same as before. Usually you need not think about it. In a long list, or with slow calculations, it pays to help.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "Every box counts how often it has rendered. Change one and see which numbers go up."
            </Paragraph>
            <Rendering />
            <Paragraph>
                "A component whose state changes renders again, and so do the components around it. A component beside it is left out, as long as its props equal the ones it had last time."
            </Paragraph>
        </Section>
        <Section title="Handlers that stay the same">
            <Paragraph>
                "A closure made while rendering is a new one each time, and never equals the last. As a prop, it makes the component that gets it render again. "
                <Code text="use_callback" />
                " keeps one closure between renders. Select a few rows with each setting."
            </Paragraph>
            <Rows />
            <Paragraph>
                "With the kept handler, a click renders two rows: the one selected before and the one selected now."
            </Paragraph>
        </Section>
        <Section title="Results that stay the same">
            <Paragraph>
                <Code text="use_memo" />
                " keeps the result of a calculation, and calculates again when one of the values it depends on differs. Here that is the limit. The color has nothing to do with it."
            </Paragraph>
            <Computing />
        </Section>
        <Section title="Things to watch for">
            <Note title="List everything that is used">
                <Paragraph>
                    "A kept closure still sees the state of the render that made it. Put such a value among the dependencies, or change the state with "
                    <Code text="update" />
                    ", which is handed the newest value."
                </Paragraph>
            </Note>
            <Note title="Nested content renders along">
                <Paragraph>
                    "Children are part of the props, and they are made anew by every render. A component that takes children renders each time the component using it does. What is inside can still be left out."
                </Paragraph>
            </Note>
            <Note title="Context renders its readers">
                <Paragraph>
                    "When the component with the provider renders, so does everything that reads the value, even if it is equal. Keep values that long lists read in props."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Surfaces} />
                " is about the next step: what is drawn again after a render. "
                <PageLink page={Page::Scrolling} />
                " has a list that only renders the rows in view."
            </Paragraph>
        </Section>
    }
}
