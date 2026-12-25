mod spanning;
mod table;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use spanning::Spanning;
use table::Table;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "How wide a column is",
    "Cells over several columns",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn GridPage() -> RsxNode {
    rsx! {
        <Paragraph>
            Use a grid when cells of different rows have to line up, as in a table or a form. You describe the columns, and the children fill them from left to right, row after row.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "A row is as tall as its tallest cell. "
                <Code text="row_align" />
                " places the others in that height. Make the table narrower to see which column gives way first."
            </Paragraph>
            <Table />
        </Section>
        <Section title="How wide a column is">
            <Paragraph>
                <Code text="GridColumn::px" />
                " always has the same width. "
                <Code text="GridColumn::fit" />
                " is as wide as its widest cell. "
                <Code text="GridColumn::flex" />
                " takes a share of what the others leave."
            </Paragraph>
            <Paragraph>
                "When a table is too narrow, the flex columns shrink first, down to their "
                <Code text="min" />
                ". Then the text in the fit columns wraps, but a word is never broken to save room."
            </Paragraph>
        </Section>
        <Section title="Cells over several columns">
            <Paragraph>
                "Wrap a child in a "
                <Code text="GridCell" />
                " to let it cover more than one column. A cell that does not fit in the rest of its row starts the next one."
            </Paragraph>
            <Spanning />
        </Section>
        <Section title="Things to watch for">
            <Note title="Grid is a component">
                <Paragraph>
                    "It comes with the component library, and is not a value of the "
                    <Code text="layout" />
                    " property like flow and flex."
                </Paragraph>
            </Note>
            <Note title="Every child is a cell">
                <Paragraph>
                    "Leaving a child out moves all the following ones. Put an empty element where a cell should stay empty."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Flow} />
                " with "
                <Code text="wrap" />
                " is simpler for cards that need not line up. "
                <PageLink page={Page::Flex} />
                " splits a single line."
            </Paragraph>
        </Section>
    }
}
