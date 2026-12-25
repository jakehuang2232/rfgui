mod notice;
mod tiles;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use notice::Notice;
use tiles::Tiles;

pub const OUTLINE: [&str; 6] = [
    "Keep state close",
    "Move without a layout",
    "Build only what is seen",
    "Measure it",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn PerformancePage() -> RsxNode {
    rsx! {
        <Paragraph>
            Most windows are fast without any effort. These habits help with the others: many elements, values that change all the time, and large parts that move.
        </Paragraph>
        <Section title="Keep state close">
            <Paragraph>
                "When state changes, the component that owns it describes everything in it again, and so do the components around it. Here that is a slider and 120 tiles. Drag the slider with each setting and watch the count."
            </Paragraph>
            <Tiles />
            <Paragraph>
                "Give what changes often a component of its own, with its state inside, and the large part another one beside it. The slider then renders by itself, and the tiles are left out."
            </Paragraph>
        </Section>
        <Section title="Move without a layout">
            <Paragraph>
                "Both ways show the same notice. With the height, everything below it gets a new place in each frame. With a transform, the notice slides over the letter, which stays where it is."
            </Paragraph>
            <Notice />
            <Paragraph>
                "For one letter, either is fine. With hundreds of elements below, choose the transform. Fading with "
                <Code text="opacity" />
                " is just as cheap."
            </Paragraph>
        </Section>
        <Section title="Build only what is seen">
            <Paragraph>
                "An element outside the view is not drawn, but it has been built and laid out, and it takes memory. For thousands of rows, use "
                <Code text="VirtualList" />
                ", which only builds the rows in view. For the panels of tabs, build the one that is open."
            </Paragraph>
        </Section>
        <Section title="Measure it">
            <Paragraph>
                "Look before you change anything. The Inspector of this window has a switch called Debug Render Time. While it is on, the terminal shows how long each step of a frame took. In your own app, the environment variable "
                <Code text="RFGUI_TRACE_RENDER_TIME" />
                " does the same, and "
                <Code text="RFGUI_TRACE_FPS" />
                " prints the frames per second."
            </Paragraph>
            <Paragraph>
                "The step with the largest number tells you what to work on. Much time before the layout means that too much renders. Much time in the layout means that sizes change which need not. If most of it is in the drawing, look at the surfaces."
            </Paragraph>
        </Section>
        <Section title="Things to watch for">
            <Note title="A debug build says little">
                <Paragraph>
                    "Build with "
                    <Code text="--release" />
                    " before you judge the speed of an app. Without optimizations, Rust code can be many times slower."
                </Paragraph>
            </Note>
            <Note title="Do not split everything">
                <Paragraph>
                    "A component costs a little as well. Split where something large sits next to something that changes often, not around every button."
                </Paragraph>
            </Note>
            <Note title="An animation nobody sees">
                <Paragraph>
                    "One loading sign that turns forever keeps the window drawing. Remove it when the loading is done, instead of making it transparent."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Frame} />
                " explains the steps that this page wants to avoid. "
                <PageLink page={Page::Memo} />
                " has more about rendering less, "
                <PageLink page={Page::Surfaces} />
                " about drawing less, and "
                <PageLink page={Page::Scrolling} />
                " shows a list of a hundred thousand rows."
            </Paragraph>
        </Section>
    }
}
