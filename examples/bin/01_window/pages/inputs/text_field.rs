use crate::rfgui::style::{Layout, Length};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Element;
use crate::rfgui_components::material_symbol::SearchIcon;
use crate::rfgui_components::{TextField, use_theme};
use crate::showcase::{Caption, Demo};
use std::rc::Rc;

#[component]
pub fn TextFields() -> RsxNode {
    let (theme, _) = use_theme();
    let name = use_state(String::new);
    let sent = use_state(|| String::from("nothing yet"));
    let error = (name.get().contains(' ')).then(|| String::from("Leave out the spaces"));
    let submit = {
        let sent = sent.clone();
        Rc::new(move |text: &str| sent.set(text.to_owned())) as Rc<dyn Fn(&str)>
    };
    rsx! {
        <Demo
            title="TextField"
            description="One line of text with a label, and a hint or what is wrong below. Type a space to see the error, and press Enter to send the name."
        >
            <Element style={{
                width: Length::px(320.0),
                max_width: Length::percent(100.0),
                layout: Layout::flow().column().no_wrap(),
                gap: theme.spacing.lg,
            }}>
                <TextField
                    label="User name"
                    placeholder="ada"
                    hint="Shown next to what you write"
                    error={error}
                    binding={name.binding()}
                    on_submit={submit}
                />
                <TextField
                    accessible_name="Search"
                    placeholder="Search"
                    start_icon={rsx! { <SearchIcon style={{ font_size: theme.typography.size.md }} /> }}
                />
                <TextField label="Plan" value="Free" disabled />
            </Element>
            <Caption text={format!("sent={}", sent.get())} />
        </Demo>
    }
}
