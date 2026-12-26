use super::driver::Driver;
use crate::TextField;
use rfgui::platform::Key;
use rfgui::ui::{AriaRole, rsx};
use rfgui::view::Element;
use std::cell::RefCell;
use std::rc::Rc;

#[test]
fn a_text_field_reports_edits_and_enter_and_says_what_is_wrong() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    let mut page = Driver::new(|state| {
        let name = state.of(String::new());
        move || {
            let note = |what: &'static str| {
                let log = log.clone();
                Rc::new(move |text: &str| log.borrow_mut().push(format!("{what} {text}")))
                    as Rc<dyn Fn(&str)>
            };
            let error = name
                .snapshot()
                .get()
                .contains(' ')
                .then(|| "No spaces".to_owned());
            rsx! {
                <Element>
                    <TextField label="Name" hint="One word" error={error} binding={name.clone()}
                        on_change={note("change")} on_submit={note("submit")} />
                </Element>
            }
        }
    });
    let description = |page: &Driver| {
        let field = page.find(AriaRole::TextBox, "Name");
        field.properties.description.unwrap_or_default()
    };
    assert_eq!(description(&page), "One word");
    // The label is above the field, at the top left of the window.
    page.click(8., 6.);
    assert_eq!(page.focused().as_deref(), Some("Name"));
    page.view.dispatch_text_input_event("a b".into());
    page.frame();
    assert_eq!(description(&page), "No spaces");
    page.key(Key::Enter);
    assert_eq!(*seen.borrow(), ["change a b", "submit a b"]);
}
