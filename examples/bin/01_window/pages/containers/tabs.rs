use crate::rfgui::style::{Layout, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Text;
use crate::rfgui_components::material_symbol::{HomeIcon, KeyIcon};
use crate::rfgui_components::{Switch, Tab, TabList, TabPanel, Tabs, use_theme};
use crate::showcase::Demo;

#[derive(Clone, Copy, PartialEq)]
enum Settings {
    General,
    Privacy,
    Billing,
}

#[component]
pub fn TabsDemo() -> RsxNode {
    let (theme, _) = use_theme();
    let shown = use_state(|| Settings::General);
    // Out here, as a panel keeps nothing while another one shows.
    let updates = use_state(|| true);
    let size = theme.typography.size.md;
    let padding = Padding::uniform(theme.spacing.sm);
    rsx! {
        <Demo
            title="Tabs"
            description="A list of tabs and the panel of the chosen one. Tab stops at the list once, and the arrow keys choose. Only the chosen panel exists."
        >
            <Tabs::<Settings> binding={shown.binding()}>
                <TabList>
                    <Tab::<Settings> value={Settings::General} label="General" icon={rsx! { <HomeIcon style={{ font_size: size }} /> }} />
                    <Tab::<Settings> value={Settings::Privacy} label="Privacy" icon={rsx! { <KeyIcon style={{ font_size: size }} /> }} />
                    <Tab::<Settings> value={Settings::Billing} label="Billing" disabled />
                </TabList>
                <TabPanel::<Settings> value={Settings::General} style={{ padding: padding, layout: Layout::flow().column() }}>
                    <Switch label="Look for updates" binding={updates.binding()} />
                </TabPanel>
                <TabPanel::<Settings> value={Settings::Privacy} style={{ padding: padding }}>
                    <Text>Nothing leaves this window.</Text>
                </TabPanel>
            </Tabs>
        </Demo>
    }
}
