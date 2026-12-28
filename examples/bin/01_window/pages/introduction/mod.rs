use crate::doc::{Code, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::pages::render_passes::breakout::Breakout;
use crate::rfgui::ui::{Binding, RsxNode, component, rsx};

pub const OUTLINE: [&str; 4] = [
    "Play a game",
    "How it is put together",
    "Where to go next",
    "Use it in a project",
];

#[component]
pub fn IntroductionPage(animation_on: &Binding<bool>) -> RsxNode {
    rsx! {
        <Paragraph>
            RFGUI is a GUI framework for Rust. You describe a window as a tree of components, and the engine works out the layout, the events and what has to be drawn. Everything here, this text included, is drawn by RFGUI.
        </Paragraph>
        <Section title="Play a game">
            <Paragraph>
                "The pointer moves the paddle, and a click sends off the ball. RFGUI has no 3D engine: an element draws the field with render passes of its own, and the buttons and the message on top are ordinary components."
            </Paragraph>
            <Breakout animation_on={animation_on.clone()} />
            <Paragraph>
                <PageLink page={Page::RenderPasses} />
                " explains how the picture is made."
            </Paragraph>
        </Section>
        <Section title="How it is put together">
            <Paragraph>
                "A component is a function that returns what to show. Its state lives in hooks, and changing the state renders the components that read it again. See "
                <PageLink page={Page::State} />
                "."
            </Paragraph>
            <Paragraph>
                "Elements are arranged by "
                <PageLink page={Page::Layout} />
                " and styled with typed properties. A property can change at once, over time, or while the pointer is over the element. See "
                <PageLink page={Page::Styling} />
                " and "
                <PageLink page={Page::Animation} />
                "."
            </Paragraph>
            <Paragraph>
                "The engine keeps the tree and what it painted. A frame starts from what changed, and nothing is drawn while nothing changes. See "
                <PageLink page={Page::Surfaces} />
                "."
            </Paragraph>
        </Section>
        <Section title="Where to go next">
            <Paragraph>
                "Read the chapters in order with the links at the end of each page, or jump to a subject in the table of contents. The chapters on components and on layout are written up, and so is "
                <PageLink page={Page::Surfaces} />
                ". The other pages are collections of demos."
            </Paragraph>
        </Section>
        <Section title="Use it in a project">
            <Paragraph>
                "Add the crates "
                <Code text="rfgui" />
                ", for the engine, and "
                <Code text="rfgui-platform" />
                ", which opens the window. The README of the repository has a complete first app."
            </Paragraph>
        </Section>
    }
}
