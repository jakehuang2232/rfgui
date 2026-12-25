mod dialog;
mod group;
mod order;
mod shortcuts;
mod steering;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use dialog::Dialog;
use group::Grouped;
use order::Order;
use shortcuts::Shortcuts;
use steering::Steering;

pub const OUTLINE: [&str; 7] = [
    "One after the other",
    "Reading keys",
    "Shortcuts",
    "One stop for a group",
    "Staying inside a dialog",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn KeyboardPage() -> RsxNode {
    rsx! {
        <Paragraph>
            "Use these props to make a window work without a mouse. At any time one element at most has the focus. It gets the keys, and Tab moves on to the next one."
        </Paragraph>
        <Section title="One after the other">
            <Paragraph>
                <Code text="focusable" />
                " lets an element take the focus. Tab visits them in the order of the tree. A negative "
                <Code text="tab_index" />
                " leaves one out, though a click can still focus it. "
                <Code text="disabled" />
                " takes it out altogether. Click A, then press Tab a few times."
            </Paragraph>
            <Order />
            <Paragraph>
                "The outline shows up as soon as you use the keyboard, but not after a click. "
                <Code text="focus_ring" />
                " changes its color and width."
            </Paragraph>
        </Section>
        <Section title="Reading keys">
            <Paragraph>
                <Code text="on_key_down" />
                " gets each key that is pressed while the element has the focus, and the ones for the elements inside it. Click the field, then use the arrow keys."
            </Paragraph>
            <Steering />
        </Section>
        <Section title="Shortcuts">
            <Paragraph>
                <Code text="shortcuts" />
                " is a list of key combinations and what they do. They work while the focus is anywhere inside the element. "
                <Code text="Shortcut::primary" />
                " stands for Cmd on a Mac and for Ctrl elsewhere."
            </Paragraph>
            <Shortcuts />
        </Section>
        <Section title="One stop for a group">
            <Paragraph>
                "Nobody wants to press Tab ten times to get past a toolbar. "
                <Code text="roving" />
                " turns a group into a single stop, and the arrow keys move within it. The toggle group of the component library does that. Start at Before."
            </Paragraph>
            <Grouped />
        </Section>
        <Section title="Staying inside a dialog">
            <Paragraph>
                "While an element with "
                <Code text="modal" />
                " is in the window, Tab stays inside it, and nothing else answers to a click. When it goes, the focus returns to where it was."
            </Paragraph>
            <Dialog />
        </Section>
        <Section title="Things to watch for">
            <Note title="Focus alone does not press a button">
                <Paragraph>
                    "Enter and Space do nothing on an element that is merely focusable. "
                    <Code text="keyboard_activation" />
                    " turns them into a click."
                </Paragraph>
            </Note>
            <Note title="The first handler to use a key should say so">
                <Paragraph>
                    "A key goes on to the parents. Call "
                    <Code text="stop_propagation" />
                    " and "
                    <Code text="prevent_default" />
                    " for the ones you have used, and leave the others alone."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::TextEditing} />
                " is about fields to type in. "
                <PageLink page={Page::Pointer} />
                " explains how events reach the parents."
            </Paragraph>
        </Section>
    }
}
