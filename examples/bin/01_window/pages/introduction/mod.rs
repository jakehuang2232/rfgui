mod panel;

use crate::doc::{Code, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use panel::TiltedPanel;

pub const OUTLINE: [&str; 4] = [
    "Try the panel",
    "How it is put together",
    "Where to go next",
    "Use it in a project",
];

#[component]
pub fn IntroductionPage() -> RsxNode {
    rsx! {
        <Paragraph>
            RFGUI is a GUI framework for Rust. You describe a window as a tree of components, and the engine works out the layout, the events and what has to be drawn. Everything here, this text included, is drawn by RFGUI.
        </Paragraph>
        <Section title="Try the panel">
            <Paragraph>
                "The panel is turned in 3D and still works: click its buttons, drag the slider, type in the field. Pointer events go through the same transform as the pixels."
            </Paragraph>
            <TiltedPanel />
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
