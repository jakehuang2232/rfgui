use crate::rfgui::ui::{RsxNode, component, rsx};
use crate::rfgui::view::Text;
use crate::rfgui_components::{Accordion, AccordionGroup};
use crate::showcase::Demo;

#[component]
pub fn Accordions() -> RsxNode {
    rsx! {
        <Demo
            title="Accordion"
            description="A titled section that expands and collapses its content, animating its height."
        >
            <AccordionGroup>
                <Accordion title="Expanded at first" default_expanded={true}>
                    <Text>Content of the first section.</Text>
                </Accordion>
                <Accordion title="Collapsed at first">
                    <Text>Content of the second section, shown once it is expanded.</Text>
                </Accordion>
                <Accordion title="Disabled" disabled={true}>
                    <Text>This content cannot be shown.</Text>
                </Accordion>
            </AccordionGroup>
        </Demo>
    }
}
