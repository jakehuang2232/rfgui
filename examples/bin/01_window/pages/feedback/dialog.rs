use crate::rfgui::style::{Layout, Length};
use crate::rfgui::ui::{ClickEvent, RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{
    Button, ButtonColor, ButtonSize, ButtonVariant, Dialog, TextField, use_theme,
};
use crate::showcase::{Caption, Demo};
use std::rc::Rc;

#[component]
pub fn Dialogs() -> RsxNode {
    let (theme, _) = use_theme();
    let rename = use_state(|| false);
    let delete = use_state(|| false);
    let name = use_state(|| String::from("Holiday plans"));
    let draft = use_state(String::new);

    let open_rename = {
        let (rename, draft, name) = (rename.clone(), draft.clone(), name.get());
        move |_: &mut ClickEvent<'_>| {
            draft.set(name.clone());
            rename.set(true);
        }
    };
    let save: Rc<dyn Fn(&str)> = {
        let (rename, name) = (rename.clone(), name.clone());
        Rc::new(move |text| {
            name.set(text.to_owned());
            rename.set(false);
        })
    };
    let save_draft = {
        let (save, draft) = (save.clone(), draft.binding());
        move |_: &mut ClickEvent<'_>| save(&draft.get_committed())
    };
    let (cancel, open_delete) = (rename.clone(), delete.clone());
    let (keep, discard) = (delete.clone(), delete.clone());
    rsx! {
        <Demo
            title="Dialog"
            description="Takes the focus and keeps the user from the rest of the window until it closes. Escape and a press beside it close the first one. The second waits for an answer."
        >
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap(),
                gap: theme.spacing.sm,
            }}>
                <Button size={Some(ButtonSize::Small)} on_click={open_rename}>Rename</Button>
                <Button size={Some(ButtonSize::Small)} color={Some(ButtonColor::Error)} on_click={move |_| open_delete.set(true)}>Delete</Button>
            </Element>
            <Caption text={format!("name={}", name.get())} />
            <Dialog open={rename.binding()} title="Rename the note" actions={rsx! {
                <Button variant={Some(ButtonVariant::Text)} on_click={move |_| cancel.set(false)}>Cancel</Button>
                <Button on_click={save_draft}>Save</Button>
            }}>
                <TextField label="Name" binding={draft.binding()} on_submit={save} />
            </Dialog>
            <Dialog open={delete.binding()} title="Delete the note?" persistent actions={rsx! {
                <Button variant={Some(ButtonVariant::Text)} on_click={move |_| keep.set(false)}>Keep</Button>
                <Button color={Some(ButtonColor::Error)} on_click={move |_| discard.set(false)}>Delete</Button>
            }}>
                <Text>It cannot be brought back. This is a demo, so nothing is lost.</Text>
            </Dialog>
        </Demo>
    }
}
