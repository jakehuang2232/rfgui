mod backgrounds;
mod borders;
mod opacity;
mod shadows;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use backgrounds::Backgrounds;
use borders::Borders;
use opacity::OpacityDemo;
use shadows::Shadows;

pub const OUTLINE: [&str; 6] = [
    "Backgrounds",
    "Borders and corners",
    "Shadows",
    "Seeing through",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn AppearancePage() -> RsxNode {
    rsx! {
        <Paragraph>
            Use these properties to make elements stand out from each other: a surface of its own, a line around it, a shadow that lifts it up. All of them are drawn on the GPU, without any image files.
        </Paragraph>
        <Section title="Backgrounds">
            <Paragraph>
                <Code text="background" />
                " takes a color or a gradient. A gradient runs along a line, out from a point, or around it, through any number of colors. A repeating one starts over after its last color, and a mirrored one goes back the way it came."
            </Paragraph>
            <Backgrounds />
        </Section>
        <Section title="Borders and corners">
            <Paragraph>
                "Each side of a "
                <Code text="border" />
                " has a width and a color, and each corner a radius of its own. "
                <Code text="border_image" />
                " paints the border with a gradient. Rounded corners also cut off what is inside, such as the band across the top of this card."
            </Paragraph>
            <Borders />
        </Section>
        <Section title="Shadows">
            <Paragraph>
                <Code text="box_shadow" />
                " takes a list, so that an element can have several. The offset moves the shadow, the blur softens its edge, and the spread makes it larger or smaller than the element. An inset shadow falls on the inside."
            </Paragraph>
            <Shadows />
        </Section>
        <Section title="Seeing through">
            <Paragraph>
                <Code text="opacity" />
                " fades an element together with everything in it, as if it were one picture. That is not the same as fading each child, where the lower one shows through the upper one."
            </Paragraph>
            <OpacityDemo />
        </Section>
        <Section title="Things to watch for">
            <Note title="A border takes room">
                <Paragraph>
                    "It makes an element without a size larger, and leaves less for the content of one that has a size. To add a border on hover without moving anything, give the element a transparent one from the start."
                </Paragraph>
            </Note>
            <Note title="A gradient hides the color">
                <Paragraph>
                    "When an element has both, only the gradient is drawn. A hover color does not show on top of it either. Change the gradient instead."
                </Paragraph>
            </Note>
            <Note title="Invisible is not gone">
                <Paragraph>
                    "An element with an opacity of 0 keeps its place and still gets clicks. Leave it out of the tree, or make it "
                    <Code text="inert" />
                    "."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Transitions} />
                " animates all of these except gradients. "
                <PageLink page={Page::Surfaces} />
                " shows what it takes to draw a frame."
            </Paragraph>
        </Section>
    }
}
