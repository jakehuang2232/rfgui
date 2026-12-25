mod cards;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{Binding, RsxNode, component, rsx};
use cards::SurfaceCards;

pub const OUTLINE: [&str; 5] = [
    "Watch it",
    "What gets a surface",
    "What this means for your UI",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn SurfacesPage(show_surfaces: &Binding<bool>) -> RsxNode {
    rsx! {
        <Paragraph>
            "RFGUI draws some elements into a texture of their own, called a surface. As long as nothing inside it changes, the surface is kept, and moving or fading it does not draw its content again."
        </Paragraph>
        <Section title="Watch it">
            <Paragraph>
                "Both cards have a surface. Pick what changes on the first one and watch the outlines: only a new number turns its outline orange, and the other card stays green all the time. An outline shows where the card is laid out, so it does not move along."
            </Paragraph>
            <SurfaceCards show_surfaces={show_surfaces.clone()} />
        </Section>
        <Section title="What gets a surface">
            <Paragraph>
                "The engine decides, and you do not have to ask for one. An element gets a surface when it has to be drawn as a whole first: it has a "
                <Code text="transform" />
                ", an "
                <Code text="opacity" />
                " below 1, or a picture from your own shader. The cards above are slightly transparent for this reason."
            </Paragraph>
            <Paragraph>
                "Everything else, scrolling content included, is drawn straight into the window and gets no outline. A single box or a single line of text that fades needs no surface either."
            </Paragraph>
        </Section>
        <Section title="What this means for your UI">
            <Paragraph>
                "Animate "
                <Code text="transform" />
                " and "
                <Code text="opacity" />
                " when you can. They leave the content of the surface alone, however much is in it. Animating a size lays the element out again and draws it again on every frame."
            </Paragraph>
            <Paragraph>
                "A window in which nothing changes draws no frames at all."
            </Paragraph>
        </Section>
        <Section title="Things to watch for">
            <Note title="One small change redraws the whole surface">
                <Paragraph>
                    "A clock inside a large transformed panel draws the panel again every second. If the clock does not have to turn with the panel, place it outside."
                </Paragraph>
            </Note>
            <Note title="Surfaces take memory">
                <Paragraph>
                    "A surface is as large as what it shows, in pixels of the display. The engine keeps up to 128 MB of them. What does not fit is still shown, but drawn again on every frame, with a red outline."
                </Paragraph>
            </Note>
            <Note title="The outlines cost something too">
                <Paragraph>
                    "While they are on, the window is drawn again on every frame. Turn them off before you measure anything."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Transform} />
                " and "
                <PageLink page={Page::Animation} />
                " show what can move without being drawn again. "
                <PageLink page={Page::CustomGpu} />
                " shows how to draw a surface with your own shader, and "
                <PageLink page={Page::Performance} />
                " what else keeps a window fast."
            </Paragraph>
        </Section>
    }
}
