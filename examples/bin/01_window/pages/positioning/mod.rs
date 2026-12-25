mod anchor;
mod clipping;
mod collision;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use anchor::Anchored;
use clipping::Clipping;
use collision::Colliding;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "Staying in view",
    "Where it is cut off",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn PositioningPage() -> RsxNode {
    rsx! {
        <Paragraph>
            Use an absolute position for what lies on top of the rest: a menu below its button, a badge on the corner of a card, a tooltip. The element is placed against another one, its anchor, and takes no room in the layout.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                <Code text="top" />
                ", "
                <Code text="right" />
                ", "
                <Code text="bottom" />
                " and "
                <Code text="left" />
                " are distances from the edges of the anchor. In percent, they are taken of its size, so a "
                <Code text="top" />
                " of 100% is just below it. "
                <Code text="origin" />
                " is the point of the element itself that goes there."
            </Paragraph>
            <Anchored />
            <Paragraph>
                "An anchor is an element that was given a name with the "
                <Code text="anchor" />
                " prop. Without one, the element is placed against the content of its parent."
            </Paragraph>
        </Section>
        <Section title="Staying in view">
            <Paragraph>
                <Code text="collision" />
                " says what to do when there is no room. "
                <Code text="Flip" />
                " tries the other side of the anchor, "
                <Code text="Fit" />
                " moves the element back inside, and "
                <Code text="FlipFit" />
                " does one after the other. The limit is the window or, as here, the parent."
            </Paragraph>
            <Colliding />
        </Section>
        <Section title="Where it is cut off">
            <Paragraph>
                "An element is cut off at the edge of its parent, and a positioned one is no exception. "
                <Code text="clip" />
                " changes that. The label here is anchored to the blue row of the list. Scroll the list with each setting."
            </Paragraph>
            <Clipping />
            <Paragraph>
                <Code text="ClipMode::Viewport" />
                " shows all of it, wherever the anchor went. That is right for menus and dialogs. "
                <Code text="ClipMode::AnchorParent" />
                " cuts it off where the anchor is cut off, so it leaves together with the row."
            </Paragraph>
        </Section>
        <Section title="Things to watch for">
            <Note title="The anchor has to come first">
                <Paragraph>
                    "An element finds the anchors that stand before it in the tree. If the name is not found, it is placed against its parent."
                </Paragraph>
            </Note>
            <Note title="It does not make room for itself">
                <Paragraph>
                    "The parent does not grow with a positioned child, and the siblings do not move out of its way."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Containers} />
                " has windows that are moved by their position. "
                <PageLink page={Page::Transitions} />
                " shows how to let an element glide to its new place."
            </Paragraph>
        </Section>
    }
}
