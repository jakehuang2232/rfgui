use crate::rfgui::style::{Border, Layout, Length, Padding, flex};
use crate::rfgui::ui::{
    ClickEvent, RsxNode, TextChangeCause, TextChangeEvent, component, rsx, use_node_ref, use_state,
};
use crate::rfgui::view::{Element, Text, TextArea};
use crate::rfgui_components::{Button, ButtonSize, ButtonVariant, use_theme};
use crate::showcase::Demo;

#[component]
pub fn SingleField() -> RsxNode {
    let (theme, _) = use_theme();
    let field = use_node_ref();
    let last_change = use_state(|| "none");
    let on_change = {
        let last_change = last_change.binding();
        move |event: &mut TextChangeEvent| {
            last_change.set(match event.cause {
                TextChangeCause::Edit => "edit",
                TextChangeCause::Undo => "undo",
                TextChangeCause::Redo => "redo",
            })
        }
    };
    let (undo, redo) = (field.clone(), field.clone());

    rsx! {
        <Demo
            title="A field on its own"
            description="A text area outside of any UndoManager keeps its own history. The buttons undo in this field through its NodeRef. A run of typing is one step, until it pauses for a second or the caret moves."
        >
            <Element style={{
                layout: Layout::flow().row().wrap(),
                gap: theme.spacing.sm,
            }}>
                <Button
                    size={Some(ButtonSize::Small)}
                    variant={Some(ButtonVariant::Outlined)}
                    on_click={move |_: &mut ClickEvent| undo.undo()}
                >Undo</Button>
                <Button
                    size={Some(ButtonSize::Small)}
                    variant={Some(ButtonVariant::Outlined)}
                    on_click={move |_: &mut ClickEvent| redo.redo()}
                >Redo</Button>
            </Element>
            <Element style={{
                layout: Layout::flex().column(),
                width: Length::px(360.0),
                height: Length::px(96.0),
                padding: Padding::uniform(theme.spacing.sm),
                background: theme.color.background.base.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                <TextArea
                    node_ref={field}
                    style={{
                        color: theme.color.text.primary.clone(),
                        font_size: theme.typography.size.sm,
                        flex: flex().grow(1.0),
                    }}
                    placeholder="Type here, then undo"
                    on_change={on_change}
                />
            </Element>
            <Text style={{ color: theme.color.text.secondary.clone() }}>
                {format!("Last change: {}", last_change.get())}
            </Text>
        </Demo>
    }
}
