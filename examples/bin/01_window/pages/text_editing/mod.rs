mod badges;
mod commands;
mod field;
mod frame;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use badges::Badges;
use commands::Commands;
use field::Field;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "Selecting and scrolling for the user",
    "Elements in place of text",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn TextEditingPage() -> RsxNode {
    rsx! {
        <Paragraph>
            "Use "
            <Code text="TextArea" />
            " wherever people type: a search field, a comment, a note of many pages. Selecting, copying, undoing and input methods such as Zhuyin and Pinyin all work without any code of yours."
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                <Code text="binding" />
                " connects the field to a state. The count below the field reads the same state, so it changes as you type."
            </Paragraph>
            <Field />
        </Section>
        <Section title="Selecting and scrolling for the user">
            <Paragraph>
                "A "
                <Code text="NodeRef" />
                " names an element, so that code elsewhere can act on it. For a field that is the focus, the selection and the scrolling. Positions count characters from the start of the text."
            </Paragraph>
            <Commands />
        </Section>
        <Section title="Elements in place of text">
            <Paragraph>
                <Code text="on_render" />
                " can show parts of the text as elements. It is handed the text and names the ranges to replace. Here every name between double braces becomes a badge. It is still text: put the caret next to one and delete it, or type a new one."
            </Paragraph>
            <Paragraph>
                "These use "
                <Code text="atom" />
                ", which makes a range count as one character: the caret steps over it and deleting takes all of it. To keep the text and only give it another look, such as a colored word that can be clicked, use "
                <Code text="range" />
                ". The caret goes through that as through any text."
            </Paragraph>
            <Badges />
        </Section>
        <Section title="Things to watch for">
            <Note title="The frame is yours">
                <Paragraph>
                    "A "
                    <Code text="TextArea" />
                    " has no size, border, background or padding. Put it into an element that has them, and let it grow to fill that element. "
                    <Code text="focus_within_ring" />
                    " on that element shows the focus around the frame instead of around the text."
                </Paragraph>
            </Note>
            <Note title="Tab depends on the number of lines">
                <Paragraph>
                    "In a field with one line, Tab moves on to the next element. In one with several it indents, and Escape before Tab leaves the field. "
                    <Code text="tab_behavior" />
                    " changes that."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Undo} />
                " joins several fields in one history. "
                <PageLink page={Page::Keyboard} />
                " explains the focus. "
                <PageLink page={Page::Inputs} />
                " has a field for numbers."
            </Paragraph>
        </Section>
    }
}
