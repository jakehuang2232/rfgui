pub mod particle_demo;
mod ripples;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::style::{Border, Length};
use crate::rfgui::ui::{Binding, RsxNode, component, rsx};
use crate::rfgui::view::Element;
use crate::rfgui_components::use_theme;
use particle_demo::ParticleDemo;
use ripples::Ripples;

pub const OUTLINE: [&str; 5] = [
    "Try it",
    "What you write",
    "Drawn when you say so",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn CustomGpuPage(animation_on: &Binding<bool>) -> RsxNode {
    let (theme, _) = use_theme();
    rsx! {
        <Paragraph>
            Some pictures cannot be put together from boxes and text: a map with a hundred thousand points, a color wheel, smoke. For these, write an element that draws itself with a shader. The rest of the window treats it like any other element.
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                "Up to a thousand particles circle around a mass that follows the pointer. Hold the left button to pull them in. Each frame moves them on the CPU and draws them all with a single call to the GPU."
            </Paragraph>
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(420.0),
                background: "#05070d",
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                <ParticleDemo animation_on={animation_on.clone()} />
            </Element>
        </Section>
        <Section title="What you write">
            <Paragraph>
                "The "
                <Code text="GpuPaintProgram" />
                " is a shader in WGSL, with one function for the corners of the triangles and one for the color of each pixel. The engine checks it when it is made, before a GPU is involved."
            </Paragraph>
            <Paragraph>
                "The "
                <Code text="GpuPaintSource" />
                " is what the shader gets to see: a block of settings, and the triangles. The element makes one in "
                <Code text="prepare_paint_resources" />
                ", which runs in each frame after the layout, when its size is known."
            </Paragraph>
            <Paragraph>
                "That is all. The engine draws the source into a surface of its own, as large as the element, and puts it into the window. Scrolling, clipping, opacity and transforms around the element all work."
            </Paragraph>
        </Section>
        <Section title="Drawn when you say so">
            <Paragraph>
                "Every source has a "
                <Code text="revision" />
                ", a number that goes up when the picture changes. As long as it stays the same, the engine shows the surface it has. This spiral is drawn while you drag a slider, and never otherwise."
            </Paragraph>
            <Ripples />
        </Section>
        <Section title="Things to watch for">
            <Note title="An old picture means an old revision">
                <Paragraph>
                    "The engine does not compare the content of two sources. If you change a setting and forget to raise the revision, you keep seeing what was there before."
                </Paragraph>
            </Note>
            <Note title="Multiply the color by its alpha">
                <Paragraph>
                    "The shader returns linear colors whose red, green and blue have been multiplied by the alpha. Without that, half transparent edges come out too bright."
                </Paragraph>
            </Note>
            <Note title="One call, and no textures">
                <Paragraph>
                    "A source with a program is a single draw with one block of settings and one list of corners or instances. For a picture that takes several steps, such as a blur, see "
                    <PageLink page={Page::RenderPasses} />
                    "."
                </Paragraph>
            </Note>
            <Note title="It has no children">
                <Paragraph>
                    "To show a label on top, put both into one container and place the label with "
                    <Code text="Position::absolute" />
                    "."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Surfaces} />
                " shows how to see when a surface is drawn again. "
                <PageLink page={Page::Positioning} />
                " places one element on another. The repository has a guide with all the methods of such an element, in "
                <Code text="guides/custom-retained-components.md" />
                "."
            </Paragraph>
        </Section>
    }
}
