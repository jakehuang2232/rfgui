use super::driver::Driver;
use crate::{Radio, RadioGroup, Tab, TabList, TabPanel, Tabs};
use rfgui::platform::Key;
use rfgui::ui::{AriaRole, RsxNode, rsx};
use rfgui::view::{Element, Text};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Size {
    Small,
    Medium,
    Large,
}

#[test]
fn arrow_keys_choose_a_radio_but_tab_does_not() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    let mut page = Driver::new(|state| {
        // Nothing is chosen yet.
        let size = state.of(None);
        move || {
            let log = log.clone();
            let on_change = Rc::new(move |size| log.borrow_mut().push(size)) as Rc<dyn Fn(_)>;
            rsx! {
                <Element>
                    <RadioGroup::<Option<Size>> label="Size" binding={size.clone()} on_change={on_change}>
                        <Radio::<Option<Size>> value={Some(Size::Small)} label="Small" />
                        <Radio::<Option<Size>> value={Some(Size::Medium)} label="Medium" disabled />
                        <Radio::<Option<Size>> value={Some(Size::Large)} label="Large" />
                    </RadioGroup>
                </Element>
            }
        }
    });
    let checked = |page: &Driver| {
        let tree = page.tree();
        let node = tree
            .nodes()
            .iter()
            .find(|n| n.properties.checked == Some(true));
        node.and_then(|n| n.properties.label.clone())
    };
    assert_eq!(page.labels(AriaRole::RadioGroup), ["Size"]);
    page.key(Key::Tab);
    assert_eq!(page.focused().as_deref(), Some("Small"));
    assert_eq!(checked(&page), None);

    page.key(Key::ArrowDown);
    assert_eq!(
        checked(&page).as_deref(),
        Some("Large"),
        "skips the disabled one"
    );
    page.key(Key::ArrowRight);
    assert_eq!(checked(&page).as_deref(), Some("Small"), "goes around");
    page.key(Key::Space);
    let disabled = page.find(AriaRole::Radio, "Medium");
    page.click_on(&disabled);
    assert_eq!(checked(&page).as_deref(), Some("Small"));
    // Choosing the same one again is no change.
    assert_eq!(*seen.borrow(), [Some(Size::Large), Some(Size::Small)]);
}

#[test]
fn tabs_show_the_panel_of_the_chosen_tab_only() {
    let mut page = Driver::new(|state| {
        let shown = state.of(Size::Small);
        move || -> RsxNode {
            rsx! {
                <Element>
                    <Tabs::<Size> binding={shown.clone()}>
                        <TabList>
                            <Tab::<Size> value={Size::Small} label="Small" />
                            <Tab::<Size> value={Size::Large} label="Large" />
                        </TabList>
                        <TabPanel::<Size> value={Size::Small}><Text>"For small"</Text></TabPanel>
                        <TabPanel::<Size> value={Size::Large}><Text>"For large"</Text></TabPanel>
                    </Tabs>
                </Element>
            }
        }
    });
    assert_eq!(page.labels(AriaRole::StaticText), ["For small"]);
    page.key(Key::Tab);
    page.key(Key::ArrowRight);
    assert_eq!(page.labels(AriaRole::StaticText), ["For large"]);
    let large = page.find(AriaRole::Tab, "Large");
    assert_eq!(
        (large.focused, large.properties.selected),
        (true, Some(true))
    );
    let small = page.find(AriaRole::Tab, "Small");
    page.click_on(&small);
    assert_eq!(page.labels(AriaRole::StaticText), ["For small"]);
}
