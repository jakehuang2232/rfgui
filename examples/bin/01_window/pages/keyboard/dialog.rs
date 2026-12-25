use crate::doc::{Container, Example};
use crate::rfgui::platform::Key;
use crate::rfgui::style::{Border, Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, Shortcut, ShortcutMap, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, ButtonVariant, use_theme};

#[component]
pub fn Dialog() -> RsxNode {
    let (theme, _) = use_theme();
    let open = use_state(|| false);
    let answer = use_state(|| "No answer yet");
    let show = open.clone();
    let close = |says: &'static str| {
        let (open, answer) = (open.clone(), answer.clone());
        move || {
            answer.set(says);
            open.set(false);
        }
    };
    let (delete, keep, escape) = (
        close("You chose to delete it"),
        close("You chose to keep it"),
        close("You pressed Escape"),
    );
    let dialog = open.get().then(|| {
        rsx! {
            <Element
                modal
                shortcuts={ShortcutMap::new().bind(Shortcut::plain(Key::Escape), move |_| escape())}
                style={{
                    width: Length::px(320.0),
                    layout: Layout::flow().column().no_wrap(),
                    gap: theme.spacing.md,
                    padding: Padding::uniform(theme.spacing.lg),
                    background: theme.color.layer.surface.clone(),
                    border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                    border_radius: theme.radius.lg,
                    box_shadow: vec![theme.shadow.level_2],
                }}
            >
                <Text>Delete the draft? The rest of the window waits for your answer.</Text>
                <Element style={{ layout: Layout::flow().row(), gap: theme.spacing.sm }}>
                    <Button size={Some(ButtonSize::Small)} on_click={move |_| delete()}>Delete</Button>
                    <Button size={Some(ButtonSize::Small)} variant={Some(ButtonVariant::Outlined)} on_click={move |_| keep()}>Keep</Button>
                </Element>
            </Element>
        }
    });
    rsx! {
        <Example>
            <Container layout={Layout::flow().column()} gap={theme.spacing.md}>
                <Button size={Some(ButtonSize::Small)} on_click={move |_| show.set(true)}>Open the dialog</Button>
                <Text style={{ color: theme.color.text.secondary.clone() }}>{answer.get()}</Text>
                {dialog}
            </Container>
        </Example>
    }
}
