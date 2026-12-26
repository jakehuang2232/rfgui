use super::driver::Driver;
use crate::{Button, Dialog};
use rfgui::platform::Key;
use rfgui::ui::{AriaRole, Binding, rsx};
use rfgui::view::{Element, Text};

fn page(persistent: bool) -> (Driver, Binding<bool>) {
    let mut shared = None;
    let page = Driver::new(|state| {
        let open = state.of(false);
        shared = Some(open.clone());
        move || {
            let (show, close) = (open.clone(), open.clone());
            rsx! {
                <Element>
                    <Button on_click={move |_| show.set(true)}>"Open"</Button>
                    <Dialog open={open.clone()} title="Delete?" width=200.0 persistent={persistent}
                        actions={rsx! { <Button on_click={move |_| close.set(false)}>"Keep"</Button> }}>
                        <Text>"It cannot be brought back."</Text>
                    </Dialog>
                </Element>
            }
        }
    });
    (page, shared.unwrap())
}

#[test]
fn a_dialog_holds_the_focus_until_it_closes() {
    let (mut page, open) = page(false);
    page.key(Key::Tab);
    for close in ["escape", "beside", "action"] {
        page.key(Key::Enter);
        assert!(page.find(AriaRole::Dialog, "Delete?").modal);
        assert_eq!(page.focused().as_deref(), Some("Keep"));
        page.key(Key::Tab);
        assert_eq!(page.focused().as_deref(), Some("Keep"), "Tab stays inside");
        // In the middle of the window is the dialog itself.
        page.click(200., 150.);
        assert!(open.get_committed());
        match close {
            "escape" => page.key(Key::Escape),
            "beside" => page.click(5., 290.),
            _ => {
                let keep = page.find(AriaRole::Button, "Keep");
                page.click_on(&keep);
            }
        }
        assert!(!open.get_committed(), "{close}");
        assert_eq!(page.labels(AriaRole::Dialog), [""; 0]);
        assert_eq!(page.focused().as_deref(), Some("Open"), "{close}");
    }
}

#[test]
fn a_persistent_dialog_waits_for_an_answer() {
    let (mut page, open) = page(true);
    open.set(true);
    page.frame();
    page.key(Key::Escape);
    page.click(5., 290.);
    assert!(open.get_committed());
    assert_eq!(page.focused().as_deref(), Some("Keep"));
}

#[test]
fn a_long_dialog_scrolls_between_its_title_and_its_actions() {
    let page = Driver::new(|state| {
        let open = state.of(true);
        move || {
            let lines: Vec<_> = (0..60)
                .map(|i| rsx! { <Text key={i}>{format!("Line {i}")}</Text> })
                .collect();
            rsx! {
                <Dialog open={open.clone()} title="Terms" actions={rsx! { <Button>"Agree"</Button> }}>
                    {lines}
                </Dialog>
            }
        }
    });
    let title = page.find(AriaRole::Heading, "Terms").bounds;
    let agree = page.find(AriaRole::Button, "Agree").bounds;
    assert!(
        title.y > 0. && agree.y + agree.height < 300.,
        "{title:?} {agree:?}"
    );
    let first = page.find(AriaRole::StaticText, "Line 0").bounds;
    assert!(
        first.y > title.y && first.height > 0. && first.y + 40. < agree.y,
        "{first:?}"
    );
}
