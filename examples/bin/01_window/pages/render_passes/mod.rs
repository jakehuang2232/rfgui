pub mod breakout;
mod canvas;
mod math;
mod passes;
mod rules;
mod scene;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::style::{Layout, Length};
use crate::rfgui::ui::{Binding, RsxNode, component, rsx};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;
use breakout::Breakout;

pub const OUTLINE: [&str; 6] = [
    "Play it",
    "From pass to pass",
    "What you write",
    "What the engine does with it",
    "Things to watch for",
    "Related pages",
];

/// The passes, with what each does.
const STEPS: [(&str, &str); 6] = [
    (
        "Shadow map",
        "What the light sees, as distances. What it cannot see lies in the shadow.",
    ),
    (
        "Reflection",
        "The scene upside down below the floor, at half the size.",
    ),
    (
        "Scene",
        "All solids, lit by a lamp and by the ball. It reads the shadow map, and the floor the reflection.",
    ),
    (
        "Shrink",
        "The brightest parts of the scene, in a smaller texture.",
    ),
    ("Blur, twice", "First across, then down. This is the glow."),
    (
        "Combine",
        "The scene and its glow, brought down to what a display can show.",
    ),
];

#[component]
fn Steps() -> RsxNode {
    let (theme, _) = use_theme();
    let steps = STEPS.iter().map(|&(name, what)| {
        rsx! {
            <Element
                key={name}
                style={{
                    width: Length::percent(100.0),
                    layout: Layout::flow().column().no_wrap(),
                }}
            >
                <Text style={{ font_weight: theme.typography.weight.bold }}>{name}</Text>
                <Text style={{ color: theme.color.text.secondary.clone() }}>{what}</Text>
            </Element>
        }
    });
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            gap: theme.spacing.sm,
        }}>
            {steps.collect::<Vec<_>>()}
        </Element>
    }
}

#[component]
pub fn RenderPassesPage(animation_on: &Binding<bool>) -> RsxNode {
    rsx! {
        <Paragraph>
            "Some pictures need more than one step. A shadow, for example, takes a look at the scene from the light before it is drawn for the eye. For these, an element brings its own render passes, and they take part in the frame like those of the engine."
        </Paragraph>
        <Section title="Play it">
            <Paragraph>
                "The pointer moves the paddle, and a click sends off the ball. The further from its middle the ball hits the paddle, the flatter it leaves."
            </Paragraph>
            <Breakout animation_on={animation_on.clone()} />
            <Paragraph>
                "RFGUI has no 3D engine. The passes of this page draw everything on the field, with their own shaders, depth buffers and lights. The buttons, the score and the message on top are ordinary components."
            </Paragraph>
        </Section>
        <Section title="From pass to pass">
            <Paragraph>
                "Seven passes make one picture:"
            </Paragraph>
            <Steps />
            <Paragraph>
                "Pick one of the textures in between above the game. It works while you play."
            </Paragraph>
        </Section>
        <Section title="What you write">
            <Paragraph>
                "A type that implements "
                <Code text="GpuPaintPasses" />
                " holds what the picture depends on, here the solids, the lights and the camera. "
                <Code text="create_resources" />
                " makes the pipelines, once per window. "
                <Code text="build" />
                " declares the textures in between and adds the passes."
            </Paragraph>
            <Paragraph>
                "Each pass is a "
                <Code text="GraphicsPass" />
                ". It says which textures it reads and writes, and later records its draw calls. The textures can hold depths, colors brighter than white, or several samples for each pixel. "
                <Code text="GpuPaintSource::from_passes" />
                " turns the whole into what an element shows, with a revision as on the page before."
            </Paragraph>
        </Section>
        <Section title="What the engine does with it">
            <Paragraph>
                "The passes join the frame graph of the window. It works out their order from what they read and write, and lends them their textures for the frame. You can add them in any order."
            </Paragraph>
            <Paragraph>
                "A pass that nobody reads from does not run. With the shadow map picked above, the page still adds all of the passes, but only the first one and the one that shows it run."
            </Paragraph>
            <Paragraph>
                "While the revision stays the same, none of the passes run. Pause the game, and the window draws no more frames."
            </Paragraph>
        </Section>
        <Section title="Things to watch for">
            <Note title="One writer for each texture">
                <Paragraph>
                    "Every texture is written by a single pass, which clears it first. To keep something from the last frame, keep the values it was drawn from. The tail of the ball is a list of places, and not what is left of older pictures."
                </Paragraph>
            </Note>
            <Note title="A mistake costs you the element">
                <Paragraph>
                    "If the passes break a rule, or one of them fails, the element stays empty and the console says why. The rest of the window is drawn as usual."
                </Paragraph>
            </Note>
            <Note title="Only what you draw yourself">
                <Paragraph>
                    "The passes cannot read what is behind the element or in the rest of the window."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::CustomGpu} />
                " is about pictures that a single shader can draw, and needs a lot less code. "
                <PageLink page={Page::Frame} />
                " shows where in a frame the passes run."
            </Paragraph>
        </Section>
    }
}
